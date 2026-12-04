//! The relay's SQLite file: the owner account, admin sessions, invites, routee instances, monthly
//! traffic and the audit log. No relay secret is stored (they're derived, see
//! `Config::instance_secret`); invite codes and session tokens are stored as SHA-256 hashes.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;

pub struct Db(Mutex<Connection>);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS owner (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    username TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    totp_sealed BLOB NOT NULL,
    totp_last_step INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    locked_until INTEGER NOT NULL DEFAULT 0,
    created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    created INTEGER NOT NULL,
    last_seen INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS invites (
    id TEXT PRIMARY KEY,
    code_hash TEXT NOT NULL UNIQUE,
    note TEXT NOT NULL,
    created INTEGER NOT NULL,
    expires INTEGER NOT NULL,
    used_at INTEGER,
    used_by TEXT
);
CREATE TABLE IF NOT EXISTS instances (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    fingerprint TEXT NOT NULL UNIQUE,
    generation INTEGER NOT NULL,
    note TEXT NOT NULL,
    created INTEGER NOT NULL,
    last_seen INTEGER,
    revoked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS traffic (
    instance_id TEXT NOT NULL,
    month TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    PRIMARY KEY (instance_id, month)
);
CREATE TABLE IF NOT EXISTS audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    ip TEXT NOT NULL,
    action TEXT NOT NULL,
    detail TEXT NOT NULL
);
";

pub fn hash(s: &str) -> String {
    routee_relay_proto::hex(&Sha256::digest(s.as_bytes()))
}

#[derive(Debug, Clone)]
pub struct Owner {
    pub username: String,
    pub password_hash: String,
    pub totp_sealed: Vec<u8>,
    pub totp_last_step: i64,
    pub failed: i64,
    pub locked_until: i64,
}

#[derive(Debug, Clone)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub generation: i64,
    pub note: String,
    pub created: i64,
    pub last_seen: Option<i64>,
    pub revoked: bool,
}

#[derive(Debug, Clone)]
pub struct Invite {
    pub id: String,
    pub note: String,
    pub created: i64,
    pub expires: i64,
}

#[derive(Debug, Clone)]
pub struct AuditRow {
    pub at: i64,
    pub ip: String,
    pub action: String,
    pub detail: String,
}

/// Why an invite didn't work. The relay answers all of them the same way to the caller.
#[derive(Debug, PartialEq)]
pub enum RedeemError {
    BadInvite,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let c = Connection::open(path)?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "foreign_keys", "ON")?;
        c.execute_batch(SCHEMA)?;
        Ok(Self(Mutex::new(c)))
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn memory() -> Self {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        Self(Mutex::new(c))
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ----- owner -----

    pub fn owner(&self) -> Option<Owner> {
        self.c()
            .query_row("SELECT username, password_hash, totp_sealed, totp_last_step, failed, locked_until FROM owner WHERE id = 1", [], |r| {
                Ok(Owner { username: r.get(0)?, password_hash: r.get(1)?, totp_sealed: r.get(2)?, totp_last_step: r.get(3)?, failed: r.get(4)?, locked_until: r.get(5)? })
            })
            .optional()
            .ok()
            .flatten()
    }

    /// Creates the owner; false if one exists already.
    pub fn create_owner(&self, username: &str, password_hash: &str, totp_sealed: &[u8], step: i64, now: i64) -> bool {
        self.c()
            .execute("INSERT OR IGNORE INTO owner (id, username, password_hash, totp_sealed, totp_last_step, created) VALUES (1, ?1, ?2, ?3, ?4, ?5)", params![username, password_hash, totp_sealed, step, now])
            .map(|n| n == 1)
            .unwrap_or(false)
    }

    pub fn login_failed(&self, lock_after: i64, lock_until: i64) {
        let c = self.c();
        let _ = c.execute("UPDATE owner SET failed = failed + 1 WHERE id = 1", []);
        let _ = c.execute("UPDATE owner SET locked_until = ?1, failed = 0 WHERE id = 1 AND failed >= ?2", params![lock_until, lock_after]);
    }

    pub fn login_ok(&self, totp_step: i64) {
        let _ = self.c().execute("UPDATE owner SET failed = 0, locked_until = 0, totp_last_step = ?1 WHERE id = 1", params![totp_step]);
    }

    // ----- sessions -----

    pub fn add_session(&self, token: &str, now: i64) {
        let _ = self.c().execute("INSERT INTO sessions (token_hash, created, last_seen) VALUES (?1, ?2, ?2)", params![hash(token), now]);
    }

    /// Checks a session token and refreshes it. Expired sessions are removed.
    pub fn session_ok(&self, token: &str, now: i64, idle: i64, max: i64) -> bool {
        let c = self.c();
        let _ = c.execute("DELETE FROM sessions WHERE last_seen < ?1 OR created < ?2", params![now - idle, now - max]);
        let n = c.execute("UPDATE sessions SET last_seen = ?1 WHERE token_hash = ?2", params![now, hash(token)]).unwrap_or(0);
        n == 1
    }

    pub fn end_session(&self, token: &str) {
        let _ = self.c().execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash(token)]);
    }

    // ----- invites -----

    pub fn add_invite(&self, code: &str, note: &str, now: i64, expires: i64) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let _ = self.c().execute(
            "INSERT INTO invites (id, code_hash, note, created, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, hash(&routee_relay_proto::normalise_invite(code)), note, now, expires],
        );
        id
    }

    pub fn open_invites(&self, now: i64) -> Vec<Invite> {
        let c = self.c();
        let mut st = c.prepare("SELECT id, note, created, expires FROM invites WHERE used_at IS NULL AND expires > ?1 ORDER BY created DESC").unwrap();
        st.query_map(params![now], |r| Ok(Invite { id: r.get(0)?, note: r.get(1)?, created: r.get(2)?, expires: r.get(3)? }))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn delete_invite(&self, id: &str) -> bool {
        self.c().execute("DELETE FROM invites WHERE id = ?1 AND used_at IS NULL", params![id]).unwrap_or(0) == 1
    }

    /// Uses up an invite and registers (or re-registers) the instance with that fingerprint, in
    /// one transaction. Returns the instance and its new generation.
    pub fn redeem(&self, code: &str, fingerprint: &str, name: &str, now: i64) -> Result<(String, i64), RedeemError> {
        let mut c = self.c();
        let tx = c.transaction().map_err(|_| RedeemError::BadInvite)?;
        let invite: Option<(String, String)> = tx
            .query_row(
                "SELECT id, note FROM invites WHERE code_hash = ?1 AND used_at IS NULL AND expires > ?2",
                params![hash(&routee_relay_proto::normalise_invite(code)), now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| RedeemError::BadInvite)?;
        let Some((invite_id, note)) = invite else { return Err(RedeemError::BadInvite) };
        let existing: Option<(String, i64)> = tx
            .query_row("SELECT id, generation FROM instances WHERE fingerprint = ?1", params![fingerprint], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(|_| RedeemError::BadInvite)?;
        let (id, generation) = match existing {
            // The same key again (routee reinstalled, or revoked and re-invited): a new secret.
            Some((id, g)) => {
                tx.execute("UPDATE instances SET generation = ?1, name = ?2, note = ?3, revoked = 0 WHERE id = ?4", params![g + 1, name, note, id]).map_err(|_| RedeemError::BadInvite)?;
                (id, g + 1)
            }
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO instances (id, name, fingerprint, generation, note, created) VALUES (?1, ?2, ?3, 1, ?4, ?5)",
                    params![id, name, fingerprint, note, now],
                )
                .map_err(|_| RedeemError::BadInvite)?;
                (id, 1)
            }
        };
        tx.execute("UPDATE invites SET used_at = ?1, used_by = ?2 WHERE id = ?3", params![now, id, invite_id]).map_err(|_| RedeemError::BadInvite)?;
        tx.commit().map_err(|_| RedeemError::BadInvite)?;
        Ok((id, generation))
    }

    // ----- instances -----

    fn instance_where(&self, clause: &str, value: &str) -> Option<Instance> {
        let sql = format!("SELECT id, name, fingerprint, generation, note, created, last_seen, revoked FROM instances WHERE {clause} = ?1");
        self.c()
            .query_row(&sql, params![value], |r| {
                Ok(Instance {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    fingerprint: r.get(2)?,
                    generation: r.get(3)?,
                    note: r.get(4)?,
                    created: r.get(5)?,
                    last_seen: r.get(6)?,
                    revoked: r.get::<_, i64>(7)? != 0,
                })
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn instance(&self, id: &str) -> Option<Instance> {
        self.instance_where("id", id)
    }

    pub fn instances(&self) -> Vec<Instance> {
        let c = self.c();
        let mut st = c.prepare("SELECT id, name, fingerprint, generation, note, created, last_seen, revoked FROM instances ORDER BY revoked, name").unwrap();
        st.query_map([], |r| {
            Ok(Instance {
                id: r.get(0)?,
                name: r.get(1)?,
                fingerprint: r.get(2)?,
                generation: r.get(3)?,
                note: r.get(4)?,
                created: r.get(5)?,
                last_seen: r.get(6)?,
                revoked: r.get::<_, i64>(7)? != 0,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    pub fn seen(&self, id: &str, now: i64) {
        let _ = self.c().execute("UPDATE instances SET last_seen = ?1 WHERE id = ?2", params![now, id]);
    }

    pub fn revoke(&self, id: &str) -> bool {
        self.c().execute("UPDATE instances SET revoked = 1, generation = generation + 1 WHERE id = ?1 AND revoked = 0", params![id]).unwrap_or(0) == 1
    }

    // ----- traffic -----

    pub fn add_traffic(&self, instance_id: &str, month: &str, bytes: u64) {
        let _ = self.c().execute(
            "INSERT INTO traffic (instance_id, month, bytes) VALUES (?1, ?2, ?3) ON CONFLICT (instance_id, month) DO UPDATE SET bytes = bytes + ?3",
            params![instance_id, month, bytes as i64],
        );
    }

    pub fn traffic(&self, instance_id: &str, month: &str) -> u64 {
        self.c()
            .query_row("SELECT bytes FROM traffic WHERE instance_id = ?1 AND month = ?2", params![instance_id, month], |r| r.get::<_, i64>(0))
            .map(|b| b as u64)
            .unwrap_or(0)
    }

    // ----- audit -----

    pub fn audit(&self, now: i64, ip: &str, action: &str, detail: &str) {
        let c = self.c();
        let _ = c.execute("INSERT INTO audit (at, ip, action, detail) VALUES (?1, ?2, ?3, ?4)", params![now, ip, action, detail]);
        // Keep a year.
        let _ = c.execute("DELETE FROM audit WHERE at < ?1", params![now - 366 * 86400]);
    }

    pub fn audit_log(&self, limit: i64) -> Vec<AuditRow> {
        let c = self.c();
        let mut st = c.prepare("SELECT at, ip, action, detail FROM audit ORDER BY id DESC LIMIT ?1").unwrap();
        st.query_map(params![limit], |r| Ok(AuditRow { at: r.get(0)?, ip: r.get(1)?, action: r.get(2)?, detail: r.get(3)? }))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }
}

/// "YYYY-MM" (UTC) for a Unix time.
pub fn month(unix: i64) -> String {
    // Days to civil date (Howard Hinnant's algorithm).
    let z = unix.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        assert_eq!(month(0), "1970-01");
        assert_eq!(month(1_796_256_000), "2026-12"); // 2026-12-02
        assert_eq!(month(951_782_400), "2000-02"); // 2000-02-29
    }

    #[test]
    fn invites_work_once_and_expire() {
        let db = Db::memory();
        db.add_invite("ABCD-efgh", "for sam", 100, 200);
        db.add_invite("old", "", 100, 150);
        let fp = "ab".repeat(32);
        assert_eq!(db.redeem("old", &fp, "pc", 160), Err(RedeemError::BadInvite));
        let (id, g) = db.redeem("abcd efgh", &fp, "pc", 150).unwrap();
        assert_eq!(g, 1);
        assert_eq!(db.redeem("abcdefgh", &fp, "pc", 150), Err(RedeemError::BadInvite));
        let inst = db.instance(&id).unwrap();
        assert_eq!(inst.note, "for sam");
        // Revoked, then invited again with the same key: same instance, new generation.
        assert!(db.revoke(&id));
        assert!(db.instance(&id).unwrap().revoked);
        db.add_invite("again", "", 300, 400);
        let (id2, g2) = db.redeem("again", &fp, "pc2", 310).unwrap();
        assert_eq!(id2, id);
        assert_eq!(g2, 3);
        assert!(!db.instance(&id).unwrap().revoked);
    }

    #[test]
    fn sessions_expire() {
        let db = Db::memory();
        db.add_session("t", 1000);
        assert!(db.session_ok("t", 1100, 1800, 43200));
        assert!(!db.session_ok("t", 1100 + 1801, 1800, 43200));
        assert!(!db.session_ok("nope", 1100, 1800, 43200));
    }

    #[test]
    fn traffic_adds_up() {
        let db = Db::memory();
        db.add_traffic("i", "2026-12", 10);
        db.add_traffic("i", "2026-12", 5);
        assert_eq!(db.traffic("i", "2026-12"), 15);
        assert_eq!(db.traffic("i", "2027-01"), 0);
    }
}
