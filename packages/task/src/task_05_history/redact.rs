use serde_json::Value;

use crate::model::Graph;

const HIDDEN: &str = "[redacted]";

fn sensitive(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace(['-', '_'], "");
    matches!(
        key.as_str(),
        "env" | "environment" | "command" | "args" | "argv" | "auth"
    ) || [
        "password",
        "passwd",
        "token",
        "secret",
        "apikey",
        "accesskey",
        "privatekey",
        "authorization",
        "credential",
        "cookie",
    ]
    .iter()
    .any(|name| key.contains(name))
}

#[derive(Default)]
pub(super) struct Redactions(Vec<String>);

impl Redactions {
    pub(super) fn from_graph(graph: &Graph) -> Self {
        let mut values = Vec::new();
        for task in &graph.tasks {
            values.extend(task.env.values().cloned());
            for (key, value) in &task.labels {
                if sensitive(key) {
                    values.push(value.clone());
                }
            }
        }
        values.retain(|v| !v.is_empty());
        values.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        values.dedup();
        Self(values)
    }

    pub(super) fn required(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn text(&self, value: &str) -> String {
        if self.0.is_empty() {
            return value.to_owned();
        }
        let mut text = String::with_capacity(value.len());
        let mut rest = value;
        while let Some(c) = rest.chars().next() {
            if let Some(secret) = self.0.iter().find(|secret| rest.starts_with(*secret)) {
                text.push_str(HIDDEN);
                rest = &rest[secret.len()..];
            } else {
                text.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        text
    }

    pub(super) fn log(&self, value: &str) -> String {
        let mut text = self.text(value);
        let unsafe_control = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
        if text.contains(unsafe_control) {
            text = text.replace(unsafe_control, "�");
        }
        const LIMIT: usize = 1024 * 1024;
        if text.len() > LIMIT {
            let mut end = LIMIT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("\n[truncated]");
        }
        text
    }

    pub(super) fn snapshot(&self, graph: &Graph) -> Graph {
        let mut snapshot = graph.clone();
        snapshot.tasks.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        for task in &mut snapshot.tasks {
            task.env.clear();
            task.command = vec![HIDDEN.into()];
            task.name = self.text(&task.name);
            task.cwd = self.text(&task.cwd);
            for value in task
                .package
                .iter_mut()
                .chain(&mut task.kind)
                .chain(&mut task.tags)
                .chain(&mut task.ignore_paths)
                .chain(&mut task.ignore_env)
            {
                *value = self.text(value);
            }
            task.tags.sort_unstable();
            task.tags.dedup();
            task.labels = task
                .labels
                .iter()
                .map(|(key, value)| {
                    let value = if sensitive(key) {
                        HIDDEN.into()
                    } else {
                        self.text(value)
                    };
                    (self.text(key), value)
                })
                .collect();
        }
        snapshot
    }

    pub(super) fn data(&self, data: &Value) -> Value {
        match data {
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, value)| {
                        if matches!(
                            key.as_str(),
                            "cpu" | "memoryMiB" | "cpuMs" | "memoryKiB" | "peakKiB"
                        ) && value.is_u64()
                        {
                            return (key.clone(), value.clone());
                        }
                        let value = match (key.as_str(), value.as_str()) {
                            ("weak" | "strong", Some(digest))
                                if digest.len() == 64
                                    && digest.bytes().all(|b| b.is_ascii_hexdigit())
                                    && !self.0.iter().any(|v| v == digest) =>
                            {
                                value.clone()
                            }
                            ("state", Some("running" | "succeeded" | "failed" | "interrupted"))
                            | ("decision", Some("hit" | "miss" | "bypass")) => value.clone(),
                            _ if sensitive(key) => HIDDEN.into(),
                            _ => self.data(value),
                        };
                        let key = if self
                            .0
                            .iter()
                            .any(|v| key == v || v.len() >= 4 && key.contains(v))
                        {
                            HIDDEN.into()
                        } else {
                            key.clone()
                        };
                        (key, value)
                    })
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(|item| self.data(item)).collect()),
            Value::String(text) => self.text(text).into(),
            _ => data.clone(),
        }
    }
}
