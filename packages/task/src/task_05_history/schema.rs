pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS task_runs (
    id TEXT PRIMARY KEY NOT NULL,
    project TEXT NOT NULL,
    revision TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('running', 'succeeded', 'failed', 'interrupted')),
    started_ms INTEGER NOT NULL,
    finished_ms INTEGER CHECK (finished_ms >= started_ms),
    graph TEXT NOT NULL CHECK (json_extract(graph, '$.version') IS 1),
    needs_redaction INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS task_active ON task_runs(project) WHERE state = 'running';
CREATE INDEX IF NOT EXISTS task_recent ON task_runs(project, started_ms DESC, id DESC);

CREATE TABLE IF NOT EXISTS task_profiles (
    run_id TEXT NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL,
    signature TEXT,
    PRIMARY KEY (run_id, task_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS task_comparable ON task_profiles(task_id, signature, run_id);

CREATE TABLE IF NOT EXISTS task_attempts (
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('running', 'succeeded', 'failed', 'interrupted')),
    start_ms INTEGER NOT NULL,
    end_ms INTEGER CHECK (end_ms >= start_ms),
    cpu_ms INTEGER NOT NULL,
    peak_kib INTEGER NOT NULL,
    cache TEXT NOT NULL CHECK (cache IN ('hit', 'miss', 'bypass')),
    reason TEXT,
    exit_code INTEGER,
    stdout TEXT NOT NULL,
    stderr TEXT NOT NULL,
    PRIMARY KEY (run_id, task_id, attempt),
    FOREIGN KEY (run_id, task_id) REFERENCES task_profiles ON DELETE CASCADE,
    CHECK ((state IN ('running', 'interrupted')) = (end_ms IS NULL))
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS task_events (
    run_id TEXT NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL,
    task_id TEXT,
    attempt INTEGER CHECK (attempt IS NULL OR task_id IS NOT NULL),
    elapsed_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    PRIMARY KEY (run_id, sequence),
    FOREIGN KEY (run_id, task_id) REFERENCES task_profiles ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS task_events_by_task ON task_events(run_id, task_id);
CREATE INDEX IF NOT EXISTS task_resource_failures ON task_events(run_id, task_id, attempt)
    WHERE kind = 'resourceFailure';
";
