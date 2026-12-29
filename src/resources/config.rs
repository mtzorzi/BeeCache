use std::{collections::BTreeMap, env, fs::File, io::Read};

type Map = BTreeMap<String, String>;
const KEYS: [&str; 8] = [
    "workers",
    "storage_bytes",
    "max_connections",
    "queue_capacity",
    "reply_buffer_limit_bytes",
    "memory_target_percent",
    "cpu_request_millis",
    "memory_request_bytes",
];

#[derive(Default)]
pub(super) struct Config(pub Map);

fn parse(input: &str) -> Result<Map, &'static str> {
    let table = input
        .parse::<toml::Table>()
        .map_err(|_| "invalid resource TOML")?;
    table
        .into_iter()
        .map(|(k, v)| {
            if !KEYS.contains(&k.as_str()) {
                return Err("unknown resource configuration key");
            }
            let value = match v {
                toml::Value::Integer(i) => i.to_string(),
                toml::Value::String(s) => s,
                _ => return Err("expected integer or string resource option"),
            };
            Ok((k, value))
        })
        .collect()
}

fn variable(key: &str) -> Result<Option<String>, &'static str> {
    env::var_os(format!("BEECACHE_{}", key.to_ascii_uppercase()))
        .map(|s| {
            s.into_string()
                .map_err(|_| "invalid resource environment encoding")
        })
        .transpose()
}

impl Config {
    pub fn load() -> Result<Self, &'static str> {
        let mut cli = Map::new();
        for arg in env::args_os().skip(1) {
            let (key, value) = arg
                .to_str()
                .and_then(|s| s.strip_prefix("--"))
                .and_then(|s| s.split_once('='))
                .ok_or("expected --option=value")?;
            let key = key.replace('-', "_");
            if !(key == "config" || KEYS.contains(&key.as_str()))
                || cli.insert(key, value.into()).is_some()
            {
                return Err("unknown or duplicate resource option");
            }
        }
        let mut settings = Map::new();
        let file = match cli.remove("config") {
            Some(path) => Some(path),
            None => variable("config")?,
        };
        if let Some(path) = file {
            let mut text = String::new();
            File::open(path)
                .map_err(|_| "cannot open resource config")?
                .take(65537)
                .read_to_string(&mut text)
                .map_err(|_| "cannot read resource config")?;
            if text.len() > 65536 {
                return Err("resource config exceeds 64 KiB");
            }
            settings = parse(&text)?;
        }
        for key in KEYS {
            if let Some(value) = match cli.remove(key) {
                Some(v) => {
                    crate::event(
                        "resource_source",
                        serde_json::json!({"key":key,"source":"cli"}),
                    );
                    Some(v)
                }
                None => {
                    let env = variable(key)?;
                    if env.is_some() {
                        crate::event(
                            "resource_source",
                            serde_json::json!({"key":key,"source":"environment"}),
                        )
                    } else if settings.contains_key(key) {
                        crate::event(
                            "resource_source",
                            serde_json::json!({"key":key,"source":"toml"}),
                        )
                    }
                    env
                }
            } {
                settings.insert(key.into(), value);
            }
        }
        Ok(Self(settings))
    }

    pub fn number(&self, key: &str) -> Result<Option<usize>, &'static str> {
        match self.0.get(key).map(String::as_str) {
            None => Ok(None),
            Some("auto") if matches!(key, "workers" | "max_connections" | "queue_capacity") => {
                Ok(None)
            }
            Some(s) => s
                .parse::<usize>()
                .ok()
                .filter(|n| *n > 0)
                .map(Some)
                .ok_or("expected positive resource integer"),
        }
    }
}

#[test]
fn resource_toml_rejects_unknown_and_duplicate_options() {
    assert!(parse("unknown=1").is_err());
    assert_eq!(
        parse("reply_buffer_limit_bytes='2KiB'").unwrap()["reply_buffer_limit_bytes"],
        "2KiB"
    );
    assert!(parse("workers=1\nworkers=2").is_err());
    assert_eq!(
        parse("storage_bytes='32M'").unwrap()["storage_bytes"],
        "32M"
    );
}
