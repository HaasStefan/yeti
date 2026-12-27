mod redact;
mod schema;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, Row, Transaction, TransactionBehavior, params, types::Null};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::model::{Attempt, Event, Graph, History, Run};
use redact::Redactions;

pub fn snapshot(graph: &Graph) -> Graph {
    Redactions::from_graph(graph).snapshot(graph)
}

pub fn redact(graph: &Graph, text: &str) -> String {
    Redactions::from_graph(graph).log(text)
}

pub struct Store {
    db: Connection,
    redactions: RefCell<BTreeMap<String, Redactions>>,
}

const INSERT_EVENT: &str =
    "INSERT INTO task_events (run_id, sequence, task_id, attempt, elapsed_ms, kind, data)
     SELECT ?1, (SELECT coalesce(max(sequence), 0) + 1 FROM task_events WHERE run_id = ?1),
            ?2, ?3, ?4, ?5, ?6
     FROM task_runs WHERE id = ?1 AND state = 'running' AND needs_redaction = ?7
     RETURNING sequence";

pub struct GuestWriter {
    db: Connection,
    run_id: String,
    needs_redaction: bool,
}

impl GuestWriter {
    pub fn sample(&self, elapsed_ms: u64, cpu_ms: u64, memory_kib: u64) -> Result<u64> {
        let data = json!({"cpuMs": cpu_ms, "memoryKiB": memory_kib});
        self.db
            .query_row(
                INSERT_EVENT,
                params![
                    self.run_id,
                    Null,
                    Null,
                    elapsed_ms,
                    "guestResource",
                    data.to_string(),
                    self.needs_redaction
                ],
                |row| row.get(0),
            )
            .context("Cannot save guest measurements. Check that the run is still active")
    }
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection> {
    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", true)?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    ensure!(
        mode == "wal",
        "Use a local filesystem with SQLite WAL support"
    );
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(db)
}

impl Store {
    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }

    pub fn open(state: &Path) -> Result<Self> {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.recursive(true).create(state)?;
        let metadata = state.symlink_metadata()?;
        ensure!(
            metadata.is_dir(),
            "Use a private state directory, not a link"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o077 == 0,
                "Set mode 0700 on the private Yeti state directory"
            );
        }
        let db = connect(&state.join("yeti.sqlite3"), OpenFlags::default())?;
        db.execute_batch(schema::SCHEMA)?;
        Ok(Self {
            db,
            redactions: RefCell::default(),
        })
    }

    pub fn guest_writer(&self, run_id: &str) -> Result<GuestWriter> {
        let needs_redaction = self
            .redactions
            .borrow()
            .get(run_id)
            .context("Start guest measurements through the store that began the run")?
            .required();
        let path = self
            .db
            .path()
            .context("Cannot locate the history database")?;
        let db = connect(Path::new(path), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.query_row(
            "SELECT 1 FROM task_runs WHERE id = ? AND state = 'running' AND needs_redaction = ?",
            params![run_id, needs_redaction],
            |_| Ok(()),
        )
        .context("Start guest measurements only for an active run")?;
        Ok(GuestWriter {
            db,
            run_id: run_id.to_owned(),
            needs_redaction,
        })
    }

    fn write(&self) -> Result<Transaction<'_>> {
        Ok(Transaction::new_unchecked(
            &self.db,
            TransactionBehavior::Immediate,
        )?)
    }

    pub fn recover(&self, project: &str) -> Result<()> {
        let tx = self.write()?;
        let id = tx.query_row(
            "SELECT max(id) FROM task_runs WHERE project = ? AND state = 'running'",
            [project],
            |row| row.get::<_, Option<String>>(0),
        )?;
        if let Some(id) = id {
            tx.execute(
                "UPDATE task_attempts SET state = 'interrupted'
                 WHERE run_id = ? AND state = 'running'",
                [&id],
            )?;
            tx.execute(
                "INSERT INTO task_events (run_id, sequence, elapsed_ms, kind, data)
                 SELECT ?1, coalesce(max(sequence), 0) + 1,
                        max(coalesce(max(elapsed_ms), 0),
                            coalesce((SELECT max(coalesce(end_ms, start_ms))
                                      FROM task_attempts WHERE run_id = ?1), 0)),
                        'interrupted', '{}'
                 FROM task_events WHERE run_id = ?1",
                [&id],
            )?;
            tx.execute(
                "UPDATE task_runs SET state = 'interrupted' WHERE id = ?",
                [&id],
            )?;
            tx.commit()?;
            self.redactions.borrow_mut().remove(&id);
        }
        Ok(())
    }

    pub fn begin(&self, run: &Run) -> Result<()> {
        self.begin_with_signatures(run, &BTreeMap::new())
    }

    pub fn begin_with_signatures(
        &self,
        run: &Run,
        signatures: &BTreeMap<String, String>,
    ) -> Result<()> {
        ensure!(
            run.state == "running" && run.finished_ms.is_none(),
            "Begin an unfinished running run"
        );
        ensure!(run.graph.version == 1, "Use graph version 1");
        let secrets = Redactions::from_graph(&run.graph);
        let snapshot = serde_json::to_string(&secrets.snapshot(&run.graph))?;
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO task_runs (id, project, revision, state, started_ms, graph, needs_redaction)
             VALUES (?, ?, ?, 'running', ?, ?, ?)",
            params![run.id, run.project, run.revision, run.started_ms, snapshot, secrets.required()],
        ).context("Cannot begin run. Use a unique ID and finish the current project run first")?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO task_profiles (run_id, task_id, signature) VALUES (?, ?, ?)",
            )?;
            for task in &run.graph.tasks {
                let signature = signatures.get(&task.id).filter(|s| !s.is_empty());
                insert.execute(params![run.id, task.id, signature])?;
            }
        }
        tx.commit()?;
        self.redactions.borrow_mut().insert(run.id.clone(), secrets);
        Ok(())
    }

    pub fn finish(&self, id: &str, state: &str, finished_ms: u64) -> Result<()> {
        ensure!(
            matches!(state, "succeeded" | "failed" | "interrupted"),
            "Use a terminal run state"
        );
        let tx = self.write()?;
        if state != "succeeded" {
            tx.execute(
                "UPDATE task_attempts SET state = 'interrupted' WHERE run_id = ? AND state = 'running'",
                [id],
            )?;
        }
        let changed = tx.execute(
            "UPDATE task_runs SET state = ?2, finished_ms = ?3
             WHERE id = ?1 AND state = 'running' AND NOT EXISTS (
                 SELECT 1 FROM task_attempts WHERE run_id = ?1 AND state = 'running')",
            params![id, state, finished_ms],
        )?;
        ensure!(
            changed == 1,
            "Select a running run and finish active attempts first"
        );
        tx.commit()?;
        self.redactions.borrow_mut().remove(id);
        Ok(())
    }

    pub fn record(&self, attempt: &Attempt) -> Result<()> {
        let active = self.redactions.borrow();
        let empty = Redactions::default();
        let secrets = active.get(&attempt.run_id).unwrap_or(&empty);
        let changed = self.db.execute(
            "INSERT INTO task_attempts
                (run_id, task_id, attempt, state, start_ms, end_ms, cpu_ms, peak_kib,
                 cache, reason, exit_code, stdout, stderr)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13
             FROM task_runs WHERE id = ?1 AND state = 'running' AND needs_redaction = ?14
             ON CONFLICT (run_id, task_id, attempt) DO UPDATE SET
                state = excluded.state, end_ms = excluded.end_ms,
                cpu_ms = excluded.cpu_ms, peak_kib = excluded.peak_kib,
                cache = excluded.cache, reason = excluded.reason, exit_code = excluded.exit_code,
                stdout = excluded.stdout, stderr = excluded.stderr
             WHERE task_attempts.state = 'running' AND task_attempts.start_ms = excluded.start_ms",
            params![
                attempt.run_id,
                attempt.task_id,
                attempt.attempt,
                attempt.state,
                attempt.start_ms,
                attempt.end_ms,
                attempt.cpu_ms,
                attempt.peak_kib,
                attempt.cache,
                attempt.reason.as_deref().map(|v| secrets.text(v)),
                attempt.exit_code,
                secrets.log(&attempt.stdout),
                secrets.log(&attempt.stderr),
                secrets.required()
            ],
        )?;
        ensure!(
            changed == 1,
            "Record an active attempt through the store that began the run"
        );
        Ok(())
    }

    pub fn event(&self, event: &Event) -> Result<u64> {
        let active = self.redactions.borrow();
        let empty = Redactions::default();
        let secrets = active.get(&event.run_id).unwrap_or(&empty);
        self.db
            .query_row(
                INSERT_EVENT,
                params![
                    event.run_id,
                    event.task_id,
                    event.attempt,
                    event.elapsed_ms,
                    event.kind,
                    serde_json::to_string(&secrets.data(&event.data))?,
                    secrets.required()
                ],
                |row| row.get(0),
            )
            .context("Emit events through the store that began the active run")
    }

    pub fn runs(&self, project: &str, limit: usize, before: Option<&str>) -> Result<Vec<Run>> {
        let tx = self.connection().unchecked_transaction()?;
        let cursor = before
            .map(|id| {
                tx.query_row(
                    "SELECT started_ms FROM task_runs WHERE project = ? AND id = ?",
                    [project, id],
                    |row| row.get::<_, u64>(0),
                )
                .context("Unknown run cursor for this project. Request the first page again")
            })
            .transpose()?;
        let mut stmt = tx.prepare(
            "SELECT id, project, revision, state, started_ms, finished_ms, graph
             FROM task_runs WHERE project = ?1 AND (?2 IS NULL OR (started_ms, id) < (?2, ?3))
             ORDER BY started_ms DESC, id DESC LIMIT ?4",
        )?;
        Ok(stmt
            .query_map(params![project, cursor, before, limit], read_run)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn run(&self, id: &str) -> Result<Run> {
        self.db
            .query_row(
                "SELECT id, project, revision, state, started_ms, finished_ms, graph
             FROM task_runs WHERE id = ?",
                [id],
                read_run,
            )
            .context("Cannot read run. Select a valid run ID from history")
    }

    pub fn attempts(&self, id: &str) -> Result<Vec<Attempt>> {
        let mut stmt = self.db.prepare(
            "SELECT run_id, task_id, attempt, state, start_ms, end_ms, cpu_ms, peak_kib,
                    cache, reason, exit_code, stdout, stderr
             FROM task_attempts WHERE run_id = ? ORDER BY task_id, attempt",
        )?;
        Ok(stmt
            .query_map([id], |row| {
                Ok(Attempt {
                    run_id: row.get(0)?,
                    task_id: row.get(1)?,
                    attempt: row.get(2)?,
                    state: row.get(3)?,
                    start_ms: row.get(4)?,
                    end_ms: row.get(5)?,
                    cpu_ms: row.get(6)?,
                    peak_kib: row.get(7)?,
                    cache: row.get(8)?,
                    reason: row.get(9)?,
                    exit_code: row.get(10)?,
                    stdout: row.get(11)?,
                    stderr: row.get(12)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn events(&self, id: &str, after: u64, limit: usize) -> Result<Vec<Event>> {
        let mut stmt = self.db.prepare(
            "SELECT sequence, run_id, task_id, attempt, elapsed_ms, kind, data
             FROM task_events WHERE run_id = ? AND sequence > ? ORDER BY sequence LIMIT ?",
        )?;
        Ok(stmt
            .query_map(params![id, after, limit], |row| {
                Ok(Event {
                    sequence: row.get(0)?,
                    run_id: row.get(1)?,
                    task_id: row.get(2)?,
                    attempt: row.get(3)?,
                    elapsed_ms: row.get(4)?,
                    kind: row.get(5)?,
                    data: json_column(row, 6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn history(&self, project: &str) -> Result<BTreeMap<String, History>> {
        self.measured(project, None)
    }

    pub fn history_for(
        &self,
        project: &str,
        signatures: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, History>> {
        self.measured(project, Some(serde_json::to_string(signatures)?))
    }

    fn measured(
        &self,
        project: &str,
        signatures: Option<String>,
    ) -> Result<BTreeMap<String, History>> {
        let mut stmt = self.db.prepare(
            "WITH measured AS (
                 SELECT a.task_id, a.end_ms - a.start_ms AS duration_ms, a.cpu_ms, a.peak_kib,
                        a.state = 'failed' AS failed,
                        CASE WHEN a.state = 'failed' THEN (
                            SELECT max(json_extract(e.data, '$.memoryMiB'))
                            FROM task_events e
                            WHERE e.run_id = a.run_id AND e.task_id = a.task_id
                              AND e.attempt = a.attempt AND e.kind = 'resourceFailure'
                              AND typeof(json_extract(e.data, '$.memoryMiB')) = 'integer'
                              AND json_extract(e.data, '$.memoryMiB') > 0
                        ) END AS pressure_mib
                 FROM task_runs r JOIN task_profiles p ON p.run_id = r.id
                 JOIN task_attempts a USING (run_id, task_id)
                 WHERE r.project = ?1 AND r.state IN ('succeeded', 'failed')
                   AND a.state IN ('succeeded', 'failed') AND a.cache != 'hit'
                   AND (?2 IS NULL OR (p.task_id, p.signature) IN (SELECT key, value FROM json_each(?2)))
             ), ranked AS (
                 SELECT task_id, duration_ms, cpu_ms,
                        max(peak_kib) OVER task AS peak_kib, sum(failed) OVER task AS failures,
                        coalesce(max(pressure_mib) OVER task, 0) AS pressure_mib,
                        row_number() OVER (
                            task ORDER BY 1.0 * cpu_ms / max(1, duration_ms) DESC, duration_ms DESC
                        ) AS cpu_rank
                 FROM measured WINDOW task AS (PARTITION BY task_id)
             )
             SELECT task_id, duration_ms, cpu_ms, peak_kib, failures, pressure_mib
             FROM ranked WHERE cpu_rank = 1",
        )?;
        Ok(stmt
            .query_map(params![project, signatures], |row| {
                Ok((
                    row.get(0)?,
                    History {
                        duration_ms: row.get(1)?,
                        cpu_ms: row.get(2)?,
                        peak_kib: row.get(3)?,
                        failures: row.get(4)?,
                        pressure_mib: row.get(5)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_history(&self, project: &str) -> Result<usize> {
        let tx = self.write()?;
        let active: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_runs WHERE project = ? AND state = 'running')",
            [project],
            |row| row.get(0),
        )?;
        ensure!(
            !active,
            "Wait for the active run to finish before deleting history"
        );
        let deleted = tx.execute("DELETE FROM task_runs WHERE project = ?", [project])?;
        tx.commit()?;
        Ok(deleted)
    }
}

fn json_column<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(index)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn read_run(row: &Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get(0)?,
        project: row.get(1)?,
        revision: row.get(2)?,
        state: row.get(3)?,
        started_ms: row.get(4)?,
        finished_ms: row.get(5)?,
        graph: json_column(row, 6)?,
    })
}
