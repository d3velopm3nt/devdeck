//! SQLite persistence: workspace hierarchy, commands, services,
//! launch profiles, layouts, and settings. Entirely local.
//!
//! The hierarchy is one self-referencing `nodes` table
//! (workspace → space → folder → project) so new node kinds and
//! arbitrary nesting never require schema changes.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

pub struct Db(pub Mutex<Connection>);

impl Db {
    /// The connection, whatever happened on the last thread to hold it.
    ///
    /// A `Mutex` poisons when a thread panics while holding it, and every
    /// `lock().unwrap()` after that panics too — so one bad row in a
    /// background sync used to take down every command that followed until
    /// the app was restarted. SQLite itself is fine after a panic: the
    /// transaction that was open rolled back when the guard dropped. So the
    /// poisoned guard is taken as-is. Use this, not `.0.lock()`.
    pub fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Node {
    pub id: i64,
    pub parent_id: Option<i64>,
    /// workspace → project → folder.
    pub kind: String,
    pub name: String,
    /// For a project: its base path (repo root). For a folder: an
    /// optional absolute-path override (empty = use rel_path under the
    /// project base path). Unused for workspaces.
    pub path: Option<String>,
    /// For a folder: subpath relative to the owning project's base path.
    pub rel_path: String,
    pub sort: i64,
    /// Optional user-picked accent color (hex, e.g. "#7C8CF8"). When null
    /// the UI derives a stable color from the node id.
    pub color: Option<String>,
    /// A word for what this node *is* — Product, Topic, Client, Area. Display
    /// only: it changes the label shown and nothing else. Deliberately free
    /// text rather than an enum, so adding a new one never means adding a
    /// kind, an icon rule or a decision at creation time.
    pub label: Option<String>,
    /// The node's own folder, absolute. Derived from the vault root and
    /// `rel_path` rather than stored, and filled in by the scan — a node has
    /// exactly one place on disk, and two columns for it could disagree.
    #[serde(default)]
    pub dir: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CommandDef {
    pub id: i64,
    pub project_id: Option<i64>, // None = global (legacy launcher commands)
    pub group_name: String,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub shell: String,
    pub sort: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServiceDef {
    pub id: i64,
    pub project_id: Option<i64>,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub env: String, // JSON object string
    pub auto_restart: bool,
    pub health_port: Option<u16>,
    /// Shell/interpreter to run the command through (path). Empty = cmd.exe.
    #[serde(default)]
    pub shell: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProfileDef {
    pub id: i64,
    pub project_id: Option<i64>,
    pub name: String,
    /// JSON array of steps:
    /// {"type":"service","id":N} | {"type":"command","id":N}
    /// | {"type":"terminal","shell":"...","cwd":"..."} | {"type":"layout","id":N}
    pub steps: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LayoutDef {
    pub id: i64,
    pub name: String,
    pub data: String, // dockview layout JSON
}

/// Where DevDeck keeps everything about this machine: the database, the
/// personal store, the attachments folder by default.
///
/// `%APPDATA%\devdeck`, unless `DEVDECK_HOME` says otherwise. The override
/// exists so a throwaway profile can be run beside the real one -- a test
/// mailbox, a screenshot run, a demo -- without touching a byte of yours.
/// `dirs` reads the known-folder API rather than the environment, so setting
/// APPDATA does nothing; this is the one switch that does.
pub fn home_dir() -> PathBuf {
    match std::env::var("DEVDECK_HOME") {
        Ok(h) if !h.trim().is_empty() => PathBuf::from(h.trim()),
        _ => dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("devdeck"),
    }
}

pub fn db_path() -> PathBuf {
    let dir = home_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("devdeck.sqlite")
}

pub fn open() -> Connection {
    let conn = Connection::open(db_path()).expect("open sqlite");
    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        -- WAL makes NORMAL safe from corruption; FULL fsynced on every one of
        -- the many small commits the background threads make.
        PRAGMA synchronous = NORMAL;
        -- Wait for another connection's lock instead of failing at once with
        -- SQLITE_BUSY (the CLI, a backup tool, a second DevDeck process).
        PRAGMA busy_timeout = 5000;
        -- Fold the write-ahead log back into devdeck.sqlite often. The default
        -- threshold (1000 pages) is never reached by a database this small, so
        -- without this the main file stays empty on a fresh install and every
        -- workspace you create lives only in devdeck.sqlite-wal. Anything that
        -- drops that sidecar -- a roaming-profile sync, a cleanup tool, copying
        -- just the .sqlite -- then looks exactly like "my workspaces vanished".
        PRAGMA wal_autocheckpoint = 32;
        "#,
    )
    .expect("pragmas");
    conn.execute_batch(CORE_SCHEMA).expect("create schema");

    conn.execute_batch(STASH_SCHEMA)
        .expect("create stash schema");
    conn.execute_batch(CONN_SCHEMA)
        .expect("create connections schema");
    conn.execute_batch(MAIL_SCHEMA).expect("create mail schema");
    conn.execute_batch(ACTIVITY_SCHEMA)
        .expect("create activity schema");
    conn.execute_batch(crate::schedule::SCHEMA)
        .expect("create schedule schema");
    conn.execute_batch(crate::focus::SCHEMA)
        .expect("create focus schema");
    conn.execute_batch(crate::calendar::PINGS_SCHEMA)
        .expect("create deadline-ping schema");
    conn.execute_batch(crate::calls::CHECKS_SCHEMA)
        .expect("create model-check schema");
    conn.execute_batch(crate::notifications::SCHEMA)
        .expect("notification schema");
    conn.execute_batch(crate::eventlog::SCHEMA)
        .expect("create events schema");
    conn.execute_batch(crate::inbox::SCHEMA)
        .expect("inbox schema");
    conn.execute_batch(crate::community::SCHEMA)
        .expect("community schema");
    conn.execute_batch(crate::community_index::SCHEMA)
        .expect("community index schema");
    conn.execute_batch(crate::community_index::SNAPSHOT_SCHEMA)
        .expect("community star-history schema");
    conn.execute_batch(crate::calls::SCHEMA)
        .expect("create model-call log schema");
    // A run that was "running" when the app was killed did not survive.
    crate::activity::close_orphan_runs(&conn);

    migrate(&conn);
    // Startup recovery has just replayed any leftover WAL; write it into the
    // main file straight away so devdeck.sqlite is a complete standalone copy.
    checkpoint(&conn);
    conn
}

/// The core model: the node hierarchy plus everything hanging off it. Split
/// out as a const (like the schemas below) so the full boot sequence an
/// upgrade replays can be exercised against an in-memory database.
pub const CORE_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS nodes (
            id INTEGER PRIMARY KEY,
            parent_id INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            name TEXT NOT NULL,
            path TEXT,
            sort INTEGER NOT NULL DEFAULT 0,
            color TEXT
        );
        CREATE TABLE IF NOT EXISTS commands (
            id INTEGER PRIMARY KEY,
            project_id INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
            group_name TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL,
            command TEXT NOT NULL,
            cwd TEXT NOT NULL DEFAULT '',
            shell TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS services (
            id INTEGER PRIMARY KEY,
            project_id INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            command TEXT NOT NULL,
            cwd TEXT NOT NULL DEFAULT '',
            env TEXT NOT NULL DEFAULT '{}',
            auto_restart INTEGER NOT NULL DEFAULT 0,
            health_port INTEGER,
            shell TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS profiles (
            id INTEGER PRIMARY KEY,
            project_id INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            steps TEXT NOT NULL DEFAULT '[]'
        );
        CREATE TABLE IF NOT EXISTS layouts (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            data TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS recents (
            kind TEXT NOT NULL,       -- command | service
            ref_id INTEGER NOT NULL,
            ts INTEGER NOT NULL,      -- unix millis of last run
            count INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (kind, ref_id)
        );
        -- Machine Setup catalog: curated packages are seeded here on first run
        -- (INSERT OR IGNORE), so every package is the user's to edit/override.
        CREATE TABLE IF NOT EXISTS machine_packages (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            source TEXT NOT NULL,
            category TEXT NOT NULL,
            blurb TEXT NOT NULL DEFAULT '',
            elevate INTEGER NOT NULL DEFAULT 0,
            custom INTEGER NOT NULL DEFAULT 0,   -- 1 = user-added
            hidden INTEGER NOT NULL DEFAULT 0,   -- 1 = curated pkg removed by user
            sort INTEGER NOT NULL DEFAULT 0
        );
"#;

/// Stash: the context-aware clip vault. `content` is NULL for anything the
/// secret heuristic flagged -- those rows are metadata only, the value never
/// reaches the disk (see stash.rs). Split out as a const so the schema and
/// its full-text index can be exercised against an in-memory database.
pub const STASH_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS stash_items (
            id INTEGER PRIMARY KEY,
            kind TEXT NOT NULL DEFAULT 'clip',     -- clip | note | screenshot
            item_type TEXT NOT NULL DEFAULT 'text',-- json|sql|url|path|jwt|uuid|hex|stacktrace|text
            title TEXT NOT NULL DEFAULT '',
            content TEXT,                          -- NULL when is_secret = 1
            note TEXT NOT NULL DEFAULT '',         -- your own text, indexed for search
            -- Screenshots: the image stays where Windows put it, so this is a
            -- link, never a copy. `content` holds the OCR text instead, which
            -- means the existing FTS triggers index it for free.
            file_path TEXT NOT NULL DEFAULT '',
            thumb TEXT NOT NULL DEFAULT '',        -- small data: URI for the list
            preview TEXT NOT NULL DEFAULT '',      -- redacted when is_secret = 1
            bytes INTEGER NOT NULL DEFAULT 0,
            hash TEXT NOT NULL DEFAULT '',         -- content fingerprint, for dedupe
            project_id INTEGER REFERENCES nodes(id) ON DELETE SET NULL,
            project_name TEXT NOT NULL DEFAULT '', -- snapshot: survives the node
            workspace_name TEXT NOT NULL DEFAULT '',
            source_app TEXT NOT NULL DEFAULT '',
            is_secret INTEGER NOT NULL DEFAULT 0,
            secret_reason TEXT NOT NULL DEFAULT '',
            pinned INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            used_count INTEGER NOT NULL DEFAULT 0,
            last_used_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS stash_created ON stash_items(created_at DESC);
        CREATE INDEX IF NOT EXISTS stash_project ON stash_items(project_id);

        -- User tags. NOCASE so "Bug" and "bug" are one tag; the first spelling
        -- you type is the one kept. A tag with no items left is pruned, so the
        -- sidebar only ever offers tags that lead somewhere.
        CREATE TABLE IF NOT EXISTS stash_tags (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            created_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS stash_item_tags (
            item_id INTEGER NOT NULL REFERENCES stash_items(id) ON DELETE CASCADE,
            tag_id INTEGER NOT NULL REFERENCES stash_tags(id) ON DELETE CASCADE,
            PRIMARY KEY (item_id, tag_id)
        );
        CREATE INDEX IF NOT EXISTS stash_item_tags_tag ON stash_item_tags(tag_id);
"#;

/// One activity stream, plus durable per-service run history. Home's feed
/// used to be derived from `recents`, which only remembers the *last* time
/// something ran -- so two runs looked like one and a crash looked like
/// nothing. These record each occurrence and survive a restart.
pub const ACTIVITY_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS activity (
            id INTEGER PRIMARY KEY,
            kind TEXT NOT NULL,   -- service|query|git|clip|screenshot|setup|update
            title TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            ok INTEGER NOT NULL DEFAULT 1,
            ref_id INTEGER,
            project_name TEXT NOT NULL DEFAULT '',
            ts INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS activity_ts ON activity(ts DESC);
        CREATE TABLE IF NOT EXISTS service_runs (
            id INTEGER PRIMARY KEY,
            service_id INTEGER NOT NULL,
            started_at INTEGER NOT NULL,
            ended_at INTEGER,
            exit_code INTEGER,
            outcome TEXT NOT NULL DEFAULT 'running'  -- running|stopped|crashed
        );
        CREATE INDEX IF NOT EXISTS service_runs_svc
            ON service_runs(service_id, started_at DESC);
"#;

/// Connections: the SQL layer. Note what is *not* here -- there is no password
/// column, and there never will be one. Credentials live in Windows Credential
/// Manager under `devdeck:connection:<id>`; SQLite holds only the parts of a
/// connection you would happily read out loud.
pub const CONN_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS connections (
            id INTEGER PRIMARY KEY,
            project_id INTEGER REFERENCES nodes(id) ON DELETE SET NULL,
            name TEXT NOT NULL,
            engine TEXT NOT NULL DEFAULT 'postgres',  -- postgres | sqlite | sqlserver
            host TEXT NOT NULL DEFAULT '',
            port INTEGER,
            database TEXT NOT NULL DEFAULT '',
            username TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL DEFAULT 0
        );
        -- Saved queries hang off their connection; deleting one takes them.
        CREATE TABLE IF NOT EXISTS conn_queries (
            id INTEGER PRIMARY KEY,
            connection_id INTEGER NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            sql TEXT NOT NULL,
            created_at INTEGER NOT NULL DEFAULT 0
        );
        -- Every run, so the history is durable rather than a UI buffer.
        CREATE TABLE IF NOT EXISTS conn_runs (
            id INTEGER PRIMARY KEY,
            connection_id INTEGER NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
            sql TEXT NOT NULL,
            ok INTEGER NOT NULL DEFAULT 0,
            row_count INTEGER NOT NULL DEFAULT 0,
            ms INTEGER NOT NULL DEFAULT 0,
            error TEXT NOT NULL DEFAULT '',
            ran_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS conn_runs_conn ON conn_runs(connection_id, ran_at DESC);
"#;

/// Mail. Same rule as Connections: there is no password column here and there
/// never will be one. IMAP and SMTP credentials live in Windows Credential
/// Manager under `devdeck:mail:<id>`; SQLite holds only the parts of an
/// account you would happily read out loud.
///
/// Messages are cached locally so search is full-text and mail still opens
/// with the network down. Attachments are metadata only until you save one --
/// syncing a mailbox must not quietly fill the disk.
pub const MAIL_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS mail_accounts (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            address TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'imap',   -- imap | gmail
            imap_host TEXT NOT NULL DEFAULT '',
            imap_port INTEGER NOT NULL DEFAULT 993,
            smtp_host TEXT NOT NULL DEFAULT '',
            smtp_port INTEGER NOT NULL DEFAULT 465,
            username TEXT NOT NULL DEFAULT '',
            signature TEXT NOT NULL DEFAULT '',
            is_default INTEGER NOT NULL DEFAULT 0,
            sort INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL DEFAULT 0,
            last_sync INTEGER NOT NULL DEFAULT 0,
            last_error TEXT NOT NULL DEFAULT ''
        );
        CREATE UNIQUE INDEX IF NOT EXISTS mail_accounts_addr ON mail_accounts(address);

        -- People. A contact is one person; the client they belong to is a node
        -- in the project tree, which is what makes a thread, an invoice and a
        -- repo able to find each other.
        CREATE TABLE IF NOT EXISTS mail_contacts (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL,
            alt_email TEXT NOT NULL DEFAULT '',
            role TEXT NOT NULL DEFAULT '',
            company TEXT NOT NULL DEFAULT '',
            phone TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '',
            node_id INTEGER REFERENCES nodes(id) ON DELETE SET NULL,
            kind TEXT NOT NULL DEFAULT 'person', -- person | bot
            created_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE UNIQUE INDEX IF NOT EXISTS mail_contacts_email ON mail_contacts(email);

        CREATE TABLE IF NOT EXISTS mail_messages (
            id INTEGER PRIMARY KEY,
            account_id INTEGER NOT NULL REFERENCES mail_accounts(id) ON DELETE CASCADE,
            uid INTEGER NOT NULL DEFAULT 0,
            message_id TEXT NOT NULL DEFAULT '',
            thread_key TEXT NOT NULL DEFAULT '',
            mailbox TEXT NOT NULL DEFAULT 'INBOX',  -- INBOX | Sent | Drafts | Archive
            from_name TEXT NOT NULL DEFAULT '',
            from_addr TEXT NOT NULL DEFAULT '',
            to_addrs TEXT NOT NULL DEFAULT '',
            cc_addrs TEXT NOT NULL DEFAULT '',
            subject TEXT NOT NULL DEFAULT '',
            preview TEXT NOT NULL DEFAULT '',
            body_text TEXT NOT NULL DEFAULT '',
            body_html TEXT NOT NULL DEFAULT '',
            raw_headers TEXT NOT NULL DEFAULT '',
            ts INTEGER NOT NULL DEFAULT 0,
            unread INTEGER NOT NULL DEFAULT 1,
            flagged INTEGER NOT NULL DEFAULT 0,
            is_bot INTEGER NOT NULL DEFAULT 0,
            contact_id INTEGER REFERENCES mail_contacts(id) ON DELETE SET NULL,
            node_id INTEGER REFERENCES nodes(id) ON DELETE SET NULL
        );
        -- One row per (account, mailbox, uid): a re-sync updates rather than
        -- duplicating, which is the difference between an inbox and a pile.
        CREATE UNIQUE INDEX IF NOT EXISTS mail_messages_uid
            ON mail_messages(account_id, mailbox, uid);
        CREATE INDEX IF NOT EXISTS mail_messages_ts ON mail_messages(ts DESC);
        CREATE INDEX IF NOT EXISTS mail_messages_thread ON mail_messages(thread_key);
        -- Everything the address book asks of a message, so answering it never
        -- reads past the bodies, which sit in front of `contact_id` in the row.
        CREATE INDEX IF NOT EXISTS mail_messages_people ON mail_messages
            (account_id, contact_id, ts, thread_key, from_addr, to_addrs, cc_addrs);

        CREATE TABLE IF NOT EXISTS mail_attachments (
            id INTEGER PRIMARY KEY,
            message_id INTEGER NOT NULL REFERENCES mail_messages(id) ON DELETE CASCADE,
            filename TEXT NOT NULL DEFAULT '',
            mime TEXT NOT NULL DEFAULT '',
            bytes INTEGER NOT NULL DEFAULT 0,
            part_index INTEGER NOT NULL DEFAULT 0,
            file_path TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS mail_attachments_msg ON mail_attachments(message_id);

        -- What the assistant said or did about a thread, kept beside the mail
        -- so its suggestions and its actions are auditable after the fact.
        CREATE TABLE IF NOT EXISTS mail_assistant (
            id INTEGER PRIMARY KEY,
            thread_key TEXT NOT NULL,
            account_id INTEGER NOT NULL DEFAULT 0,
            kind TEXT NOT NULL DEFAULT 'summary', -- summary | draft | action
            body TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'new',   -- new | accepted | dismissed | done
            created_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS mail_assistant_thread ON mail_assistant(thread_key);

        -- A learn run: one decision, one batch, one receipt.
        --
        -- The row IS the receipt. It is written when the batch is sent and
        -- never rewritten, because a receipt you can edit afterwards is not a
        -- receipt -- and the counts here are what actually left the machine,
        -- not what an estimate said would.
        CREATE TABLE IF NOT EXISTS learn_runs (
            id INTEGER PRIMARY KEY,
            started_at INTEGER NOT NULL DEFAULT 0,
            finished_at INTEGER NOT NULL DEFAULT 0,
            provider TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'sent',   -- sent | done | failed
            depth TEXT NOT NULL DEFAULT 'full',    -- full | headers
            people INTEGER NOT NULL DEFAULT 0,
            threads INTEGER NOT NULL DEFAULT 0,
            messages INTEGER NOT NULL DEFAULT 0,
            attachments INTEGER NOT NULL DEFAULT 0,
            chars INTEGER NOT NULL DEFAULT 0,
            tokens INTEGER NOT NULL DEFAULT 0,
            held_back INTEGER NOT NULL DEFAULT 0,
            -- The thread keys, as JSON. The point of the receipt is that you
            -- can check the claim rather than trust it, and you cannot check a
            -- count.
            thread_keys TEXT NOT NULL DEFAULT '[]',
            held_json TEXT NOT NULL DEFAULT '[]',
            error TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS learn_runs_started ON learn_runs(started_at DESC);

        -- One proposed fact, waiting for a yes.
        --
        -- Proposals live here rather than in the deck or the personal store
        -- because nothing is written to either until you say so: a declined
        -- proposal must leave a "no" behind so it is not offered twice, and a
        -- "no" is not a note about you.
        CREATE TABLE IF NOT EXISTS learn_facts (
            id INTEGER PRIMARY KEY,
            run_id INTEGER NOT NULL REFERENCES learn_runs(id) ON DELETE CASCADE,
            -- thing = about a client, a project, an invoice. you = about you.
            -- Which one decides the store, and getting it wrong puts personal
            -- notes in somebody's pull request.
            kind TEXT NOT NULL DEFAULT 'thing',
            text TEXT NOT NULL DEFAULT '',
            -- Where it came from, in words you can check.
            source TEXT NOT NULL DEFAULT '',
            -- The evidence, as thread keys.
            thread_keys TEXT NOT NULL DEFAULT '[]',
            contact_id INTEGER NOT NULL DEFAULT 0,
            space TEXT NOT NULL DEFAULT '',
            node_id INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'proposed', -- proposed | kept | declined
            -- Where it went once kept. Empty until then.
            written_to TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL DEFAULT 0,
            decided_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS learn_facts_run ON learn_facts(run_id);
        CREATE INDEX IF NOT EXISTS learn_facts_status ON learn_facts(status);

        -- One row per person a run read: the model's summary of them and
        -- the one decision about their card. The facts under the card are
        -- in learn_facts, by run and contact.
        CREATE TABLE IF NOT EXISTS learn_people (
            id INTEGER PRIMARY KEY,
            run_id INTEGER NOT NULL REFERENCES learn_runs(id) ON DELETE CASCADE,
            contact_id INTEGER NOT NULL DEFAULT 0,
            name TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'proposed', -- proposed | kept | declined
            decided_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS learn_people_run ON learn_people(run_id);
"#;

/// The Stash full-text index: an external-content FTS5 table kept in sync by
/// triggers, over title + content + your note. Secrets index as an empty
/// string for content, since theirs is NULL -- so a flagged clip stays
/// findable by its title and note without its value ever entering the index.
pub const STASH_FTS_SCHEMA: &str = r#"
        CREATE VIRTUAL TABLE IF NOT EXISTS stash_fts
            USING fts5(title, content, note, content='stash_items', content_rowid='id');
        CREATE TRIGGER IF NOT EXISTS stash_fts_ai AFTER INSERT ON stash_items BEGIN
            INSERT INTO stash_fts(rowid, title, content, note)
                VALUES (new.id, new.title, coalesce(new.content, ''), new.note);
        END;
        CREATE TRIGGER IF NOT EXISTS stash_fts_ad AFTER DELETE ON stash_items BEGIN
            INSERT INTO stash_fts(stash_fts, rowid, title, content, note)
                VALUES ('delete', old.id, old.title, coalesce(old.content, ''), old.note);
        END;
        CREATE TRIGGER IF NOT EXISTS stash_fts_au AFTER UPDATE ON stash_items BEGIN
            INSERT INTO stash_fts(stash_fts, rowid, title, content, note)
                VALUES ('delete', old.id, old.title, coalesce(old.content, ''), old.note);
            INSERT INTO stash_fts(rowid, title, content, note)
                VALUES (new.id, new.title, coalesce(new.content, ''), new.note);
        END;
"#;

/// Bump when STASH_FTS_SCHEMA's columns change -- the index is dropped and
/// rebuilt, since `CREATE VIRTUAL TABLE IF NOT EXISTS` won't reshape one that
/// already exists (and a stale index silently returns wrong results).
const STASH_FTS_VERSION: &str = "2";

/// Fold the write-ahead log into the main database file and reset it, so
/// devdeck.sqlite alone holds every workspace, project, command and service.
/// Called on open and again before the app exits or hides to the tray.
pub fn checkpoint(conn: &Connection) {
    // execute_batch (not pragma_update) because wal_checkpoint returns a row.
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
}

/// Checkpoint via the managed connection, skipping quietly if the state is
/// gone or the lock is poisoned -- this runs on shutdown paths that must not
/// panic.
pub fn checkpoint_state(app: &tauri::AppHandle) {
    if let Some(db) = app.try_state::<Db>() {
        {
            let conn = db.conn();
            checkpoint(&conn);
        }
    }
}

/// Schema/data migrations that run on every open (each is idempotent).
/// Bring an older database up to the current model.
///
/// Public so tests can build a database the same way boot does — `CORE_SCHEMA`
/// alone is the *original* shape, and a test that skips this is testing a
/// schema no running copy of DevDeck has.
pub fn migrate(conn: &Connection) {
    // A learn card for an organisation: what it is to the business, what it
    // has to do with, which business, and every contact at it.
    // A business's card says what it is (an organisation, or someone on its
    // own team), a team member's title, and the people at an organisation.
    if conn
        .prepare("SELECT kind FROM learn_people LIMIT 1")
        .is_err()
    {
        for sql in [
            "ALTER TABLE learn_people ADD COLUMN kind TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE learn_people ADD COLUMN title TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE learn_people ADD COLUMN contacts TEXT NOT NULL DEFAULT '[]'",
        ] {
            let _ = conn.execute(sql, []);
        }
    }
    if conn
        .prepare("SELECT role FROM learn_people LIMIT 1")
        .is_err()
    {
        for sql in [
            "ALTER TABLE learn_people ADD COLUMN role TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE learn_people ADD COLUMN relates TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE learn_people ADD COLUMN business INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE learn_people ADD COLUMN contact_ids TEXT NOT NULL DEFAULT '[]'",
        ] {
            let _ = conn.execute(sql, []);
        }
    }

    // An install records what it agreed to run, rather than looking it up in
    // an index afterwards. Without these, only starter-catalogue entries could
    // become callable servers — anything installed from the registry recorded
    // a row and then silently never appeared in the permission matrix.
    if conn
        .prepare("SELECT command FROM community_installed LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE community_installed ADD COLUMN command TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE community_installed ADD COLUMN tool_id TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // The folders a server offers that are not one of the four we file into.
    // On Gmail these are your labels; on other hosts they are folders you made.
    // Recorded rather than synced: seeing that a label exists costs one row,
    // and fetching its mail costs minutes, so the fetch waits until you open
    // it.
    //
    // `remote` is the name on the wire, which is what SELECT needs -- Gmail's
    // is "[Gmail]/Something" or "Work/Clients" and the display name is not.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mail_labels (
             id INTEGER PRIMARY KEY,
             account_id INTEGER NOT NULL REFERENCES mail_accounts(id) ON DELETE CASCADE,
             remote TEXT NOT NULL,
             name TEXT NOT NULL DEFAULT '',
             seen_at INTEGER NOT NULL DEFAULT 0,
             synced_at INTEGER NOT NULL DEFAULT 0
         );
         CREATE UNIQUE INDEX IF NOT EXISTS mail_labels_one
             ON mail_labels(account_id, remote);",
    )
    .ok();

    // Mail cached before the folder mapping was fixed is wrong and a re-sync
    // cannot correct it: rows are keyed by (account, mailbox, uid), so messages
    // filed under the wrong mailbox are never revisited, only added to. Until
    // this, every folder a server offered that we did not recognise -- Spam,
    // Trash, Starred, and every label anyone had ever made -- was stored as
    // INBOX.
    //
    // Messages are a cache and a sync rebuilds them, so clearing is the cheap
    // correct answer. Done once, marked by a setting, because doing it on every
    // launch would throw away a perfectly good mailbox every time.
    if setting_get_conn(conn, "mail.refiled_v1")
        .ok()
        .flatten()
        .is_none()
    {
        let _ = conn.execute("DELETE FROM mail_messages", []);
        let _ = setting_set_conn(conn, "mail.refiled_v1", "done");
    }

    // What reading an attachment produced. Empty means nobody has tried yet,
    // which is different from having tried and found nothing -- and that
    // difference is the whole reason there is a state rather than a nullable
    // text column.
    if conn
        .prepare("SELECT extract_state FROM mail_attachments LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE mail_attachments ADD COLUMN extract_state TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE mail_attachments ADD COLUMN extract_note TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // Which space a mailbox belongs to. Used as the SUGGESTED destination for
    // a fact learned from it, never as a rule -- a business inbox is full of
    // ordinary life, and a guess that is right eight times in ten files two
    // facts in the wrong company where nobody notices.
    if conn
        .prepare("SELECT space FROM mail_accounts LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE mail_accounts ADD COLUMN space TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // A mail account can be reached with a password or with Google's consent.
    // Existing rows keep the only thing they ever were, which is why the
    // default is 'password' rather than empty: a blank auth would read as
    // "unknown" everywhere and there is nothing unknown about them.
    if conn
        .prepare("SELECT auth FROM mail_accounts LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE mail_accounts ADD COLUMN auth TEXT NOT NULL DEFAULT 'password'",
            [],
        );
    }

    // A schedule can be a moment as well as a rhythm: a calendar needs the
    // 2pm on the 11th that a recurrence cannot say.
    if conn.prepare("SELECT at_ms FROM schedules LIMIT 1").is_err() {
        let _ = conn.execute("ALTER TABLE schedules ADD COLUMN at_ms INTEGER", []);
        let _ = conn.execute(
            "ALTER TABLE schedules ADD COLUMN duration_min INTEGER NOT NULL DEFAULT 0",
            [],
        );
    }

    // A bot's heartbeat belongs to a manager, not to a folder: a manager is a
    // file at the vault root now and can be responsible for several spaces or
    // none.
    if conn
        .prepare("SELECT manager FROM schedules LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE schedules ADD COLUMN manager TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // A schedule can warn you before it starts, and can say what it is for.
    if conn
        .prepare("SELECT remind_min FROM schedules LIMIT 1")
        .is_err()
    {
        let _ = conn.execute(
            "ALTER TABLE schedules ADD COLUMN remind_min INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute("ALTER TABLE schedules ADD COLUMN last_remind INTEGER", []);
        let _ = conn.execute(
            "ALTER TABLE schedules ADD COLUMN feature TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE schedules ADD COLUMN work_item TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // v2 model: add folder rel_path, and collapse the old
    // workspace→space→folder→project tree into workspace→project→folder.
    let has_rel_path = conn.prepare("SELECT rel_path FROM nodes LIMIT 1").is_ok();
    if !has_rel_path {
        let _ = conn.execute(
            "ALTER TABLE nodes ADD COLUMN rel_path TEXT NOT NULL DEFAULT ''",
            [],
        );
    }
    // Per-node accent color (nullable).
    let has_color = conn.prepare("SELECT color FROM nodes LIMIT 1").is_ok();
    if !has_color {
        let _ = conn.execute("ALTER TABLE nodes ADD COLUMN color TEXT", []);
    }
    // Free-text label on a node (Product / Topic / Client / …).
    let has_label = conn.prepare("SELECT label FROM nodes LIMIT 1").is_ok();
    if !has_label {
        let _ = conn.execute("ALTER TABLE nodes ADD COLUMN label TEXT", []);
    }
    // Per-service shell/interpreter.
    let has_svc_shell = conn.prepare("SELECT shell FROM services LIMIT 1").is_ok();
    if !has_svc_shell {
        let _ = conn.execute(
            "ALTER TABLE services ADD COLUMN shell TEXT NOT NULL DEFAULT ''",
            [],
        );
    }
    // Stash full-text index. FTS5 is compiled into the bundled SQLite, but a
    // build without it must not take the whole app down on startup -- so this
    // runs on its own and the outcome is remembered. When it fails, search
    // degrades to a substring scan and the UI says so, rather than quietly
    // returning nothing.
    // Stash notes: added after the vault shipped, so existing rows need the
    // column before the FTS triggers below can reference it.
    let has_note = conn.prepare("SELECT note FROM stash_items LIMIT 1").is_ok();
    if !has_note {
        let _ = conn.execute(
            "ALTER TABLE stash_items ADD COLUMN note TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    // Screenshots: link + thumbnail, added after the vault shipped.
    for (col, ddl) in [
        (
            "file_path",
            "ALTER TABLE stash_items ADD COLUMN file_path TEXT NOT NULL DEFAULT ''",
        ),
        (
            "thumb",
            "ALTER TABLE stash_items ADD COLUMN thumb TEXT NOT NULL DEFAULT ''",
        ),
    ] {
        if conn
            .prepare(&format!("SELECT {col} FROM stash_items LIMIT 1"))
            .is_err()
        {
            let _ = conn.execute(ddl, []);
        }
    }
    // One row per screenshot file, so a rescan can't stash the same one twice.
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS stash_file ON stash_items(file_path)
           WHERE file_path <> ''",
        [],
    );

    // Reshape the full-text index when its column set changes. Dropping the
    // triggers first matters: they reference stash_fts, and a rebuild against
    // the old shape would fail halfway and leave a half-indexed vault.
    let fts_v = setting_get_conn(conn, "stash_fts_v").ok().flatten();
    if fts_v.as_deref() != Some(STASH_FTS_VERSION) {
        let _ = conn.execute_batch(
            "DROP TRIGGER IF EXISTS stash_fts_ai;
             DROP TRIGGER IF EXISTS stash_fts_ad;
             DROP TRIGGER IF EXISTS stash_fts_au;
             DROP TABLE IF EXISTS stash_fts;",
        );
    }
    let fts_ok = conn.execute_batch(STASH_FTS_SCHEMA).is_ok();
    if fts_ok && fts_v.as_deref() != Some(STASH_FTS_VERSION) {
        // Repopulate from stash_items, then record the version -- only after a
        // clean rebuild, so a failure here retries on the next launch.
        if conn
            .execute("INSERT INTO stash_fts(stash_fts) VALUES ('rebuild')", [])
            .is_ok()
        {
            let _ = setting_set_conn(conn, "stash_fts_v", STASH_FTS_VERSION);
        }
    }
    crate::stash::set_fts_available(fts_ok);

    let done = setting_get_conn(conn, "model_v2").ok().flatten().is_some();
    if !done {
        // Old 'space' nodes become projects (they were the app-grouping
        // level); any old leaf 'project' nodes become folders.
        let _ = conn.execute(
            "UPDATE nodes SET kind = 'folder' WHERE kind = 'project'",
            [],
        );
        let _ = conn.execute("UPDATE nodes SET kind = 'project' WHERE kind = 'space'", []);
        let _ = setting_set_conn(conn, "model_v2", "1");
    }
}

fn row_to_node(row: &rusqlite::Row) -> rusqlite::Result<Node> {
    Ok(Node {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        kind: row.get(2)?,
        name: row.get(3)?,
        path: row.get(4)?,
        rel_path: row.get(5)?,
        sort: row.get(6)?,
        color: row.get(7)?,
        label: row.get(8)?,
        dir: String::new(),
    })
}

// ---------- tree ----------

/// The workspace the demo puts its projects in, created once and reused.
///
/// Its own workspace rather than whichever you happen to be looking at: the
/// demo deletes and re-seeds its folders on every run, and doing that inside
/// your real workspace would put throwaway projects next to yours.
pub fn demo_workspace(conn: &Connection) -> Result<i64, String> {
    if let Ok(id) = conn.query_row(
        "SELECT id FROM nodes WHERE parent_id IS NULL AND kind = 'workspace' AND name = ?1",
        params!["Demo"],
        |r| r.get::<_, i64>(0),
    ) {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO nodes (parent_id, kind, name, path) VALUES (NULL, 'workspace', 'Demo', NULL)",
        [],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

/// A project node at `path` under `parent`, matched on the path rather than the
/// name: the path is what makes two records the same project, and re-running
/// the demo must reuse the node rather than pile up duplicates beside it.
pub fn upsert_project(
    conn: &Connection,
    parent: i64,
    name: &str,
    path: &std::path::Path,
) -> Result<i64, String> {
    let p = path.to_string_lossy().to_string();
    if let Ok(id) = conn.query_row(
        "SELECT id FROM nodes WHERE kind = 'project' AND path = ?1",
        params![p],
        |r| r.get::<_, i64>(0),
    ) {
        conn.execute(
            "UPDATE nodes SET name = ?1 WHERE id = ?2",
            params![name, id],
        )
        .map_err(err)?;
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO nodes (parent_id, kind, name, path) VALUES (?1, 'project', ?2, ?3)",
        params![parent, name, p],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

/// Every node, straight from a connection.
///
/// The command below is the same query behind Tauri's `State`. This exists
/// because the AI Workspace has to read the tree during startup, before there
/// is a command to call — and because a project list assembled from anywhere
/// but this table is a second source of truth, which is exactly what the
/// merge removed.
/// One node by id, straight from the index.
pub fn node_by_id(conn: &Connection, id: i64) -> Result<Node, String> {
    conn.query_row(
        "SELECT id, parent_id, kind, name, path, rel_path, sort, color, label FROM nodes WHERE id = ?1",
        params![id],
        row_to_node,
    )
    .map_err(err)
}

pub fn nodes_on(conn: &Connection) -> Result<Vec<Node>, String> {
    let mut stmt = conn
        .prepare("SELECT id, parent_id, kind, name, path, rel_path, sort, color, label FROM nodes ORDER BY sort, id")
        .map_err(err)?;
    let nodes = stmt
        .query_map([], row_to_node)
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(nodes)
}

#[tauri::command(async)]
pub fn tree_list(db: tauri::State<Db>) -> Result<Vec<Node>, String> {
    let conn = db.conn();
    nodes_on(&conn)
}

#[tauri::command(async)]
pub fn node_create(
    db: tauri::State<Db>,
    parent_id: Option<i64>,
    kind: String,
    name: String,
    path: Option<String>,
    rel_path: Option<String>,
) -> Result<Node, String> {
    let conn = db.conn();
    conn.execute(
        "INSERT INTO nodes (parent_id, kind, name, path, rel_path) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            parent_id,
            kind,
            name,
            path,
            rel_path.clone().unwrap_or_default()
        ],
    )
    .map_err(err)?;
    let id = conn.last_insert_rowid();
    Ok(Node {
        id,
        parent_id,
        kind,
        name,
        path,
        rel_path: rel_path.unwrap_or_default(),
        sort: 0,
        color: None,
        label: None,
        dir: String::new(),
    })
}

/// Set (or clear, with an empty string) a node's display label.
#[tauri::command(async)]
pub fn node_set_label(db: tauri::State<Db>, id: i64, label: String) -> Result<(), String> {
    let conn = db.conn();
    let v = label.trim();
    conn.execute(
        "UPDATE nodes SET label = ?1 WHERE id = ?2",
        params![if v.is_empty() { None } else { Some(v) }, id],
    )
    .map_err(err)?;
    Ok(())
}

#[tauri::command(async)]
pub fn node_rename(db: tauri::State<Db>, id: i64, name: String) -> Result<(), String> {
    let conn = db.conn();
    conn.execute(
        "UPDATE nodes SET name = ?1 WHERE id = ?2",
        params![name, id],
    )
    .map_err(err)?;
    Ok(())
}

/// Update a project's base path / a folder's paths (and optionally name).
#[tauri::command(async)]
pub fn node_update(
    db: tauri::State<Db>,
    id: i64,
    name: Option<String>,
    path: Option<String>,
    rel_path: Option<String>,
    color: Option<String>,
    kind: Option<String>,
) -> Result<(), String> {
    let conn = db.conn();
    // Kind follows the folder: a node with a path is a project, one without is
    // a container. The UI never asks for a kind directly, so this is only ever
    // set alongside the path that justified it.
    if let Some(kind) = kind {
        conn.execute(
            "UPDATE nodes SET kind = ?1 WHERE id = ?2",
            params![kind, id],
        )
        .map_err(err)?;
    }
    if let Some(name) = name {
        conn.execute(
            "UPDATE nodes SET name = ?1 WHERE id = ?2",
            params![name, id],
        )
        .map_err(err)?;
    }
    if let Some(color) = color {
        // Empty string clears the override back to the derived color.
        let val: Option<String> = if color.trim().is_empty() {
            None
        } else {
            Some(color)
        };
        conn.execute(
            "UPDATE nodes SET color = ?1 WHERE id = ?2",
            params![val, id],
        )
        .map_err(err)?;
    }
    if let Some(path) = path {
        conn.execute(
            "UPDATE nodes SET path = ?1 WHERE id = ?2",
            params![path, id],
        )
        .map_err(err)?;
    }
    if let Some(rel_path) = rel_path {
        conn.execute(
            "UPDATE nodes SET rel_path = ?1 WHERE id = ?2",
            params![rel_path, id],
        )
        .map_err(err)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn node_delete(db: tauri::State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    conn.execute("DELETE FROM nodes WHERE id = ?1", params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- commands ----------

fn row_to_command(row: &rusqlite::Row) -> rusqlite::Result<CommandDef> {
    Ok(CommandDef {
        id: row.get(0)?,
        project_id: row.get(1)?,
        group_name: row.get(2)?,
        name: row.get(3)?,
        command: row.get(4)?,
        cwd: row.get(5)?,
        shell: row.get(6)?,
        sort: row.get(7)?,
    })
}

#[tauri::command(async)]
pub fn commands_list(db: tauri::State<Db>) -> Result<Vec<CommandDef>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare(
            "SELECT id, project_id, group_name, name, command, cwd, shell, sort
             FROM commands ORDER BY sort, id",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], row_to_command)
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

#[tauri::command(async)]
pub fn command_save(db: tauri::State<Db>, cmd: CommandDef) -> Result<i64, String> {
    let conn = db.conn();
    if cmd.id <= 0 {
        conn.execute(
            "INSERT INTO commands (project_id, group_name, name, command, cwd, shell)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                cmd.project_id,
                cmd.group_name,
                cmd.name,
                cmd.command,
                cmd.cwd,
                cmd.shell
            ],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    } else {
        conn.execute(
            "UPDATE commands SET project_id=?1, group_name=?2, name=?3, command=?4, cwd=?5, shell=?6
             WHERE id=?7",
            params![cmd.project_id, cmd.group_name, cmd.name, cmd.command, cmd.cwd, cmd.shell, cmd.id],
        )
        .map_err(err)?;
        Ok(cmd.id)
    }
}

#[tauri::command(async)]
pub fn command_delete(db: tauri::State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    conn.execute("DELETE FROM commands WHERE id = ?1", params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- services ----------

fn row_to_service(row: &rusqlite::Row) -> rusqlite::Result<ServiceDef> {
    Ok(ServiceDef {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        command: row.get(3)?,
        cwd: row.get(4)?,
        env: row.get(5)?,
        auto_restart: row.get::<_, i64>(6)? != 0,
        health_port: row.get::<_, Option<i64>>(7)?.map(|p| p as u16),
        shell: row.get(8)?,
    })
}

#[tauri::command(async)]
pub fn services_list(db: tauri::State<Db>) -> Result<Vec<ServiceDef>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare(
            "SELECT id, project_id, name, command, cwd, env, auto_restart, health_port, shell
             FROM services ORDER BY id",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], row_to_service)
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

/// Resolve a node's working directory (mirrors the frontend rule):
/// project → base path; folder → absolute override, else project base +
/// rel_path. Returns "" if it can't be resolved.
/// The folder a node works in: the repository it names, or its own place in
/// the vault.
///
/// This is the rule, and it lives here because it had drifted into four copies
/// — the scheduler, bots, the frontend, and this one. This was the oldest and
/// had gone quietly wrong: it walked up to the owning *project* and joined its
/// path with `rel_path`, which used to mean "subpath inside that project" and
/// has meant "path from the vault root" since folders became real. So a service
/// on a folder with no cwd of its own resolved to a directory that has never
/// existed, and did it silently.
///
/// A workspace resolves like anything else. It is a folder in the vault with a
/// place on disk, so it can own a command or a service.
/// Where what we *know* about a node lives: its `.devdeck`, its plan, its
/// features, its `_bot.md`.
///
/// Always the vault folder, never the repository — even for a node that names
/// one. Two reasons, and they are the same reason twice: nothing of ours
/// should ever turn up in somebody's pull request, and a folder with no
/// repository needs the answer to be the same shape as one that has a
/// repository, or half the app works on topics and the other half does not.
///
/// This is the pair to [`node_dir`], which answers the *other* question —
/// where work runs. Keeping one function for both is what let a bot write its
/// plan into a repository while the runtime looked for it in the vault, so the
/// bot woke an agent into a feature that did not exist there.
pub fn node_deck_dir(conn: &Connection, node: &Node) -> Option<PathBuf> {
    let root = setting_get_conn(conn, crate::vault::ROOT_KEY).ok()??;
    if node.rel_path.trim().is_empty() {
        return None;
    }
    Some(
        std::path::Path::new(&root).join(node.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR)),
    )
}

pub fn node_deck_dir_by_id(conn: &Connection, node_id: i64) -> Option<PathBuf> {
    node_deck_dir(conn, &node_by_id(conn, node_id).ok()?)
}

/// Where work *runs*: the repository if the node names one, else its vault
/// folder. Commands, services and terminals want this — `npm run dev` belongs
/// in the repository, not beside it.
pub fn node_dir(conn: &Connection, node: &Node) -> Option<PathBuf> {
    if let Some(p) = node.path.as_ref().filter(|p| !p.trim().is_empty()) {
        return Some(PathBuf::from(p));
    }
    let root = setting_get_conn(conn, crate::vault::ROOT_KEY).ok()??;
    if node.rel_path.trim().is_empty() {
        return None;
    }
    Some(
        std::path::Path::new(&root).join(node.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR)),
    )
}

pub fn node_dir_by_id(conn: &Connection, node_id: i64) -> Option<PathBuf> {
    node_dir(conn, &node_by_id(conn, node_id).ok()?)
}

/// The same answer as a string, empty when there is none.
pub fn resolve_node_dir(conn: &Connection, node_id: i64) -> String {
    node_dir_by_id(conn, node_id)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn service_get(conn: &Connection, id: i64) -> Result<ServiceDef, String> {
    conn.query_row(
        "SELECT id, project_id, name, command, cwd, env, auto_restart, health_port, shell
         FROM services WHERE id = ?1",
        params![id],
        row_to_service,
    )
    .map_err(err)
}

#[tauri::command(async)]
pub fn service_save(db: tauri::State<Db>, svc: ServiceDef) -> Result<i64, String> {
    let conn = db.conn();
    if svc.id <= 0 {
        conn.execute(
            "INSERT INTO services (project_id, name, command, cwd, env, auto_restart, health_port, shell)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                svc.project_id,
                svc.name,
                svc.command,
                svc.cwd,
                svc.env,
                svc.auto_restart as i64,
                svc.health_port.map(|p| p as i64),
                svc.shell
            ],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    } else {
        conn.execute(
            "UPDATE services SET project_id=?1, name=?2, command=?3, cwd=?4, env=?5, auto_restart=?6, health_port=?7, shell=?8
             WHERE id=?9",
            params![
                svc.project_id,
                svc.name,
                svc.command,
                svc.cwd,
                svc.env,
                svc.auto_restart as i64,
                svc.health_port.map(|p| p as i64),
                svc.shell,
                svc.id
            ],
        )
        .map_err(err)?;
        Ok(svc.id)
    }
}

#[tauri::command(async)]
pub fn service_delete(db: tauri::State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    conn.execute("DELETE FROM services WHERE id = ?1", params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- profiles ----------

#[tauri::command(async)]
pub fn profiles_list(db: tauri::State<Db>) -> Result<Vec<ProfileDef>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT id, project_id, name, steps FROM profiles ORDER BY id")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ProfileDef {
                id: row.get(0)?,
                project_id: row.get(1)?,
                name: row.get(2)?,
                steps: row.get(3)?,
            })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

#[tauri::command(async)]
pub fn profile_save(db: tauri::State<Db>, profile: ProfileDef) -> Result<i64, String> {
    let conn = db.conn();
    if profile.id <= 0 {
        conn.execute(
            "INSERT INTO profiles (project_id, name, steps) VALUES (?1, ?2, ?3)",
            params![profile.project_id, profile.name, profile.steps],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    } else {
        conn.execute(
            "UPDATE profiles SET project_id=?1, name=?2, steps=?3 WHERE id=?4",
            params![profile.project_id, profile.name, profile.steps, profile.id],
        )
        .map_err(err)?;
        Ok(profile.id)
    }
}

#[tauri::command(async)]
pub fn profile_delete(db: tauri::State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    conn.execute("DELETE FROM profiles WHERE id = ?1", params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- layouts ----------

#[tauri::command(async)]
pub fn layouts_list(db: tauri::State<Db>) -> Result<Vec<LayoutDef>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT id, name, data FROM layouts ORDER BY name")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(LayoutDef {
                id: row.get(0)?,
                name: row.get(1)?,
                data: row.get(2)?,
            })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

#[tauri::command(async)]
pub fn layout_save(db: tauri::State<Db>, name: String, data: String) -> Result<(), String> {
    let conn = db.conn();
    conn.execute(
        "INSERT INTO layouts (name, data) VALUES (?1, ?2)
         ON CONFLICT(name) DO UPDATE SET data = excluded.data",
        params![name, data],
    )
    .map_err(err)?;
    Ok(())
}

#[tauri::command(async)]
pub fn layout_delete(db: tauri::State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    conn.execute("DELETE FROM layouts WHERE id = ?1", params![id])
        .map_err(err)?;
    Ok(())
}

// ---------- settings ----------

#[tauri::command(async)]
pub fn setting_get(db: tauri::State<Db>, key: String) -> Result<Option<String>, String> {
    let conn = db.conn();
    setting_get_conn(&conn, &key)
}

pub fn setting_get_conn(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    match conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    ) {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command(async)]
pub fn setting_set(db: tauri::State<Db>, key: String, value: String) -> Result<(), String> {
    let conn = db.conn();
    setting_set_conn(&conn, &key, &value)
}

pub fn setting_set_conn(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(err)?;
    Ok(())
}

/// Forget a setting entirely.
///
/// Different from writing an empty value: a key that is gone is a key nothing
/// will read back and re-apply, which is the point when a row has been folded
/// into a better record and must not speak again.
pub fn setting_delete_conn(conn: &Connection, key: &str) -> Result<(), String> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![key])
        .map_err(err)?;
    Ok(())
}

// ---------- recents (for the widget's Recent view + search ranking) ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Recent {
    pub kind: String, // command | service
    pub ref_id: i64,
    pub ts: i64,
    pub count: i64,
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn recent_bump_conn(conn: &Connection, kind: &str, ref_id: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO recents (kind, ref_id, ts, count) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT(kind, ref_id) DO UPDATE SET ts = excluded.ts, count = count + 1",
        params![kind, ref_id, now_millis()],
    )
    .map_err(err)?;
    Ok(())
}

#[tauri::command(async)]
pub fn recent_bump(db: tauri::State<Db>, kind: String, ref_id: i64) -> Result<(), String> {
    let conn = db.conn();
    recent_bump_conn(&conn, &kind, ref_id)
}

#[tauri::command(async)]
pub fn recents_list(db: tauri::State<Db>) -> Result<Vec<Recent>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT kind, ref_id, ts, count FROM recents ORDER BY ts DESC")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Recent {
                kind: row.get(0)?,
                ref_id: row.get(1)?,
                ts: row.get(2)?,
                count: row.get(3)?,
            })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

pub(crate) fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything `open()` does to an existing database, minus the PRAGMAs and
    /// the on-disk path -- i.e. exactly what the first launch after an upgrade
    /// replays.
    fn boot(conn: &Connection) {
        conn.execute_batch(CORE_SCHEMA).expect("core schema");
        conn.execute_batch(STASH_SCHEMA).expect("stash schema");
        conn.execute_batch(CONN_SCHEMA).expect("conn schema");
        conn.execute_batch(MAIL_SCHEMA).expect("mail schema");
        conn.execute_batch(ACTIVITY_SCHEMA)
            .expect("activity schema");
        migrate(conn);
    }

    fn read_tree(conn: &Connection) -> Vec<Node> {
        let mut stmt = conn
            .prepare(
                "SELECT id, parent_id, kind, name, path, rel_path, sort, color, label
                 FROM nodes ORDER BY sort, id",
            )
            .expect("tree_list prepares");
        stmt.query_map([], row_to_node)
            .expect("tree_list runs")
            .collect::<Result<Vec<_>, _>>()
            .expect("every row decodes")
    }

    /// "My workspaces vanished after the update" was never the database, and
    /// this is the assertion that keeps it that way: a tree saved by an older
    /// DevDeck survives the boot migrations and is still readable through the
    /// exact query `tree_list` uses.
    #[test]
    fn upgrading_an_old_database_keeps_its_workspaces() {
        let conn = Connection::open_in_memory().unwrap();
        // The pre-v2 shape: no rel_path, no color, and the old
        // workspace -> space -> project nesting.
        conn.execute_batch(
            r#"
            CREATE TABLE nodes (
                id INTEGER PRIMARY KEY,
                parent_id INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                path TEXT,
                sort INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO nodes (id, parent_id, kind, name, path) VALUES
                (1, NULL, 'workspace', 'Innotrack', NULL),
                (2, 1,    'space',     'x-platform', 'C:\repos\x-platform'),
                (3, 2,    'project',   'api',       NULL);
            "#,
        )
        .unwrap();

        boot(&conn);

        let nodes = read_tree(&conn);
        assert_eq!(nodes.len(), 3, "the migration must not drop a single node");
        assert_eq!(nodes[0].kind, "workspace");
        assert_eq!(nodes[0].name, "Innotrack");
        // v2 model: the old grouping 'space' becomes the project, and an old
        // leaf 'project' becomes a folder inside it.
        assert_eq!(nodes[1].kind, "project");
        assert_eq!(nodes[1].path.as_deref(), Some(r"C:\repos\x-platform"));
        assert_eq!(nodes[2].kind, "folder");
        // The columns added by migrations must decode, not error: a NULL in
        // either would make tree_list fail and the deck render empty.
        assert_eq!(nodes[1].rel_path, "");
        assert!(nodes[1].color.is_none());
    }

    /// Migrations run on every open, so the second launch after an upgrade has
    /// to be a no-op rather than a reshuffle -- the v2 pass would otherwise
    /// demote every project to a folder on each start.
    #[test]
    fn booting_again_changes_nothing() {
        let conn = Connection::open_in_memory().unwrap();
        boot(&conn);
        conn.execute(
            "INSERT INTO nodes (id, parent_id, kind, name, path, rel_path)
             VALUES (1, NULL, 'workspace', 'Innotrack', NULL, ''),
                    (2, 1, 'project', 'x-platform', 'C:\\repos\\x-platform', '')",
            [],
        )
        .unwrap();

        let before = read_tree(&conn);
        boot(&conn);
        boot(&conn);
        let after = read_tree(&conn);

        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(before.iter()) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.kind, b.kind, "kinds must survive a repeated migration");
            assert_eq!(a.name, b.name);
        }
    }
}

#[cfg(test)]
mod node_dir_tests {
    use super::*;

    fn world() -> (Connection, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("devdeck-nodedir-{}", std::process::id()));
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CORE_SCHEMA).unwrap();
        migrate(&conn);
        setting_set_conn(&conn, crate::vault::ROOT_KEY, &root.to_string_lossy()).unwrap();
        (conn, root)
    }

    fn node(
        conn: &Connection,
        id: i64,
        parent: Option<i64>,
        kind: &str,
        name: &str,
        rel: &str,
        path: &str,
    ) {
        conn.execute(
            "INSERT INTO nodes (id, parent_id, kind, name, path, rel_path, sort) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
            params![id, parent, kind, name, path, rel],
        )
        .unwrap();
    }

    /// The two directories are different questions, and for a node that names
    /// a repository they are different answers.
    ///
    /// One function used to answer both. That put a bot's `_bot.md` and its
    /// `.devdeck/features` inside the repository, while the agent runtime read
    /// features from the vault folder — so on any project with a repository a
    /// bot woke an agent into a feature that did not exist there, and our
    /// files turned up in somebody's pull request on the way.
    #[test]
    fn a_repo_backed_node_runs_in_the_repo_and_keeps_its_deck_in_the_vault() {
        let (conn, root) = world();
        node(&conn, 1, None, "workspace", "Innotrack", "Innotrack", "");
        node(
            &conn,
            2,
            Some(1),
            "project",
            "x-platform",
            "Innotrack/x-platform",
            r"C:\repos\x-platform",
        );

        // Work runs where the code is.
        assert_eq!(
            node_dir_by_id(&conn, 2),
            Some(std::path::PathBuf::from(r"C:\repos\x-platform"))
        );
        // What we know about it stays in the vault.
        assert_eq!(
            node_deck_dir_by_id(&conn, 2),
            Some(root.join("Innotrack").join("x-platform"))
        );
        assert_ne!(node_dir_by_id(&conn, 2), node_deck_dir_by_id(&conn, 2));
    }

    /// With no repository the two agree, which is why nothing noticed: every
    /// bot built so far has been on a plain vault folder.
    #[test]
    fn without_a_repository_both_answers_are_the_same_folder() {
        let (conn, _root) = world();
        node(&conn, 1, None, "workspace", "Fitness", "Fitness", "");
        assert_eq!(node_dir_by_id(&conn, 1), node_deck_dir_by_id(&conn, 1));
    }

    /// A workspace is a folder in the vault with a place on disk, so it can own
    /// a command or a service. It used to resolve to nothing at all.
    #[test]
    fn a_workspace_has_a_working_directory() {
        let (conn, root) = world();
        node(&conn, 1, None, "workspace", "Innotrack", "Innotrack", "");
        assert_eq!(node_dir_by_id(&conn, 1), Some(root.join("Innotrack")));
    }

    /// The bug this replaced: a folder's directory was built by walking up to
    /// the owning project and joining its path with `rel_path` — which has
    /// meant "from the vault root" since folders became real. So a service on a
    /// folder resolved into a directory that never existed, silently.
    #[test]
    fn a_folder_sits_under_the_vault_root_not_under_its_project() {
        let (conn, root) = world();
        node(&conn, 1, None, "workspace", "Innotrack", "Innotrack", "");
        node(
            &conn,
            2,
            Some(1),
            "project",
            "x-platform",
            "Innotrack/x-platform",
            r"C:\repos\x-platform",
        );
        node(
            &conn,
            3,
            Some(2),
            "folder",
            "notes",
            "Innotrack/x-platform/notes",
            "",
        );

        // The project works in the repository it names.
        assert_eq!(
            node_dir_by_id(&conn, 2),
            Some(std::path::PathBuf::from(r"C:\repos\x-platform"))
        );

        // The folder works in its own place in the vault — *not* inside the
        // repository, which is what the old rule produced.
        let dir = node_dir_by_id(&conn, 3).unwrap();
        assert_eq!(dir, root.join("Innotrack").join("x-platform").join("notes"));
        assert!(
            !dir.to_string_lossy().contains(r"C:\repos"),
            "it must not be joined onto the repository: {}",
            dir.display()
        );
    }

    /// A node with nowhere to work says so, rather than resolving to the empty
    /// string and running wherever the process happened to be.
    #[test]
    fn a_node_with_no_place_on_disk_has_no_directory() {
        let (conn, _root) = world();
        node(&conn, 1, None, "workspace", "Nowhere", "", "");
        assert_eq!(node_dir_by_id(&conn, 1), None);
        assert_eq!(resolve_node_dir(&conn, 1), "");
        assert_eq!(
            resolve_node_dir(&conn, 404),
            "",
            "and so does a node that is not there"
        );
    }
}
