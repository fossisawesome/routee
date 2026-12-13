//! Redacts secrets and personal details from text before it is sent to a judge. The judge is
//! a third-party model by default, so what it reads leaves the machine.

use regex::Regex;
use std::sync::OnceLock;

fn patterns() -> &'static [(Regex, &'static str)] {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            (Regex::new(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----").unwrap(), "[redacted key]"),
            (
                Regex::new(r"\b(aa_[A-Za-z0-9_\-]{16,}|sk-[A-Za-z0-9_\-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{35}|xox[baprs]-[A-Za-z0-9\-]{10,})")
                    .unwrap(),
                "[redacted key]",
            ),
            (Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._\-]{16,}").unwrap(), "Bearer [redacted]"),
            // `.env`-style lines: the name stays, the value goes.
            (
                Regex::new(r"(?mi)^(\s*(?:export\s+)?[A-Za-z0-9_]*(?:KEY|TOKEN|SECRET|PASSWORD|PASSWD|PASS|CREDENTIAL)(?:_[A-Za-z0-9_]+)?\s*[=:]\s*).+$").unwrap(),
                "${1}[redacted]",
            ),
            // A secret named in running text (`use DB_PASSWORD=hunter2`), wherever it sits.
            (Regex::new(r"(?i)\b([A-Z0-9_]*(?:KEY|TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL)(?:_[A-Z0-9_]+)?\s*[=:]\s*)\S+").unwrap(), "${1}[redacted]"),
            (Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap(), "[email]"),
        ]
    })
}

/// The text with secrets, keys, `.env` values and email addresses replaced.
pub fn redact(text: &str) -> String {
    patterns().iter().fold(text.to_string(), |t, (re, rep)| re.replace_all(&t, *rep).into_owned())
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn api_keys_and_tokens_are_removed() {
        let out = redact("use key sk-ant-api03-AbCdEf1234567890XYZ and ghp_abcdefghijklmnopqrstuvwxyz0123");
        assert!(!out.contains("sk-ant"), "{out}");
        assert!(!out.contains("ghp_"), "{out}");
        assert!(out.contains("[redacted key]"));
    }

    #[test]
    fn env_style_secret_values_go_but_their_names_stay() {
        let out = redact("DATABASE_HOST=db.local\nAPI_TOKEN=abc123def\nexport MY_SECRET = hunter2");
        assert!(out.contains("DATABASE_HOST=db.local"), "ordinary settings stay: {out}");
        assert!(out.contains("API_TOKEN=[redacted]"), "{out}");
        assert!(out.contains("MY_SECRET = [redacted]"), "{out}");
        assert!(!out.contains("abc123def") && !out.contains("hunter2"));
    }

    #[test]
    fn bearer_tokens_private_keys_and_emails_are_removed() {
        let out = redact("Authorization: Bearer abcdefghijklmnop1234\n-----BEGIN OPENSSH PRIVATE KEY-----\nMIIEabc\n-----END OPENSSH PRIVATE KEY-----\nmail me at kirk@example.com");
        assert!(!out.contains("abcdefghijklmnop1234"));
        assert!(!out.contains("MIIEabc"));
        assert!(!out.contains("kirk@example.com"));
    }

    #[test]
    fn a_secret_named_in_running_text_is_removed() {
        let out = redact("use DB_PASSWORD=hunter2 for this, and set GITHUB_TOKEN: abc");
        assert!(!out.contains("hunter2") && !out.contains("abc"), "{out}");
        assert!(out.contains("DB_PASSWORD=[redacted]"), "{out}");
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        let text = "fix the off-by-one in paginate(), max_tokens: 400, see src/app.rs";
        assert_eq!(redact(text), text);
    }
}