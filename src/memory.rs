use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::{env, fs, path::PathBuf};

pub struct Memory(Connection);

impl Memory {
    pub fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = match env::var_os("QUERI_DEMO_STATE_DIR") {
            Some(path) if !path.is_empty() => PathBuf::from(path),
            Some(_) => return Err("empty state directory".into()),
            None => PathBuf::from(".queri-demo"),
        };
        if !dir.exists() {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&dir)
                .or_else(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })?;
        }
        let meta = fs::symlink_metadata(&dir)?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err("use a private directory (mode 0700)".into());
        }
        // SQLite NOFOLLOW also checks ancestors. Resolve trusted parent aliases
        // (for example the system temporary directory) and keep the state leaf literal.
        let name = dir
            .file_name()
            .ok_or("choose a dedicated state subdirectory")?;
        let parent = dir
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let path = parent.canonicalize()?.join(name).join("episodes.sqlite3");
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() || meta.nlink() != 1 => {
                return Err("unsafe database entry".into());
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let mut db = Connection::open_with_flags(
            &path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let id: u32 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        if id == 0 {
            let count: i64 =
                tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
            if count != 0 {
                return Err("unrecognized database".into());
            }
            tx.execute_batch("PRAGMA application_id=1363428431;
                CREATE TABLE episodes(id INTEGER PRIMARY KEY, created TEXT DEFAULT CURRENT_TIMESTAMP,
                kind TEXT NOT NULL, prompt TEXT NOT NULL, answer TEXT NOT NULL);")?;
        } else if id != 1363428431 {
            return Err("unrecognized database".into());
        }
        tx.commit()?;
        Ok(Self(db))
    }

    pub fn save(&self, kind: &str, prompt: &str, answer: &str) -> rusqlite::Result<()> {
        self.0.execute(
            "INSERT INTO episodes(kind,prompt,answer) VALUES(?1,?2,?3)",
            params![kind, prompt, answer],
        )?;
        Ok(())
    }

    pub fn last_note(&self) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT answer FROM episodes WHERE kind='note' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn last_search(&self) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT prompt FROM episodes WHERE kind='search' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn last_prompt(&self) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT prompt FROM episodes ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
    }
}
