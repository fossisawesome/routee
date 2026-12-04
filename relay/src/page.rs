//! The admin page's HTML, in routee's look (src/styles.css): one monospace font, box-drawn panels
//! with the label in the top border, square bordered buttons. Every value is escaped with [`esc`].

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

const CSS: &str = r#"
:root{--bg:#0d0f12;--panel:#12151a;--border:#2a2f38;--fg:#d6dae0;--dim:#8b93a1;--accent:#e5a54b;--accent2:#c49bff;--ok:#7ec27e;--err:#e06c6c;
--font:"JetBrains Mono","Cascadia Mono",Consolas,ui-monospace,monospace;--ease:cubic-bezier(.23,1,.32,1)}
*{box-sizing:border-box}html,body{margin:0}
body{background:var(--bg);color:var(--fg);font:13px/1.55 var(--font);-webkit-font-smoothing:antialiased;min-height:100vh;display:flex;flex-direction:column}
::selection{background:color-mix(in srgb,var(--accent) 35%,transparent)}
a{color:var(--accent2)}
:focus-visible{outline:1px solid var(--accent);outline-offset:1px}
.titlebar,.statusbar{display:flex;gap:16px;align-items:center;padding:6px 16px}
.titlebar{border-bottom:1px solid var(--border)}
.statusbar{background:var(--panel);border-top:1px solid var(--border);color:var(--dim);margin-top:auto}
.brand{font-weight:700;color:var(--accent)}.spacer{flex:1}
main{padding:28px 32px;display:flex;flex-wrap:wrap;gap:28px;align-content:flex-start;max-width:1200px}
.col{flex:1 1 440px;min-width:0;display:flex;flex-direction:column;gap:28px}
.box{position:relative;border:1px solid var(--border);padding:16px 14px 12px;display:flex;flex-direction:column;gap:6px;min-width:0}
.box-label{position:absolute;top:-10px;left:10px;background:var(--bg);padding:0 6px;color:var(--dim);white-space:nowrap}
.box.focus{border-color:var(--accent)}.box.focus>.box-label{color:var(--accent)}
.box.bad{border-color:var(--err)}.box.bad>.box-label{color:var(--err)}
.dim{color:var(--dim)}.acc{color:var(--accent)}.ok{color:var(--ok)}.err{color:var(--err)}.bold{font-weight:700}
.row{display:flex;flex-wrap:wrap;gap:10px;align-items:center}
.btn{background:transparent;border:1px solid var(--border);color:var(--fg);padding:4px 12px;min-height:32px;cursor:pointer;font:inherit;transition:transform 160ms var(--ease),border-color 120ms ease}
.btn:active{transform:scale(.97)}
@media (hover:hover) and (pointer:fine){.btn:hover{border-color:var(--dim)}}
.btn.primary{border-color:var(--accent);color:var(--accent)}
.btn.solid{background:var(--accent);border-color:var(--accent);color:var(--bg);font-weight:700}
.btn.danger{border-color:var(--err);color:var(--err)}
.field{background:var(--panel);border:1px solid var(--border);color:var(--fg);padding:6px 10px;min-height:34px;width:100%;font:inherit}
.kv{display:grid;grid-template-columns:max-content minmax(0,1fr);column-gap:14px;row-gap:8px;align-items:center}
.kv label{color:var(--dim)}
table.tui{border-collapse:collapse;width:100%}
table.tui th{color:var(--dim);font-weight:400;text-align:left;padding:2px 14px 6px 0}
table.tui td{padding:3px 14px 3px 0;vertical-align:middle}
.code{background:var(--panel);padding:8px 10px;word-break:break-all;user-select:all}
.big{font-size:18px;font-weight:700;color:var(--accent);letter-spacing:.04em}
.scroll-x{overflow-x:auto}
form{margin:0}
.qr svg{width:200px;height:200px;background:#fff;padding:8px}
@media (prefers-reduced-motion:reduce){.btn{transition:none}}
"#;

pub fn layout(section: &str, right: &str, body: &str, status: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="referrer" content="same-origin"><title>routee relay</title><style>{CSS}</style></head>
<body><header class="titlebar"><span class="brand">routee</span><span class="dim">relay · {section}</span><span class="spacer"></span>{right}</header>
<main>{body}</main><footer class="statusbar">{status}</footer></body></html>"#,
        section = esc(section),
    )
}

pub fn boxed(label: &str, class: &str, inner: &str) -> String {
    format!(r#"<section class="box {class}"><span class="box-label">{}</span>{inner}</section>"#, esc(label))
}

/// A form posting to `action` with one button (escaped label). No scripts anywhere: the page's
/// content security policy forbids them.
pub fn button_form(action: &str, label: &str, class: &str) -> String {
    format!(r#"<form method="post" action="{}"><button class="btn {class}" type="submit">{}</button></form>"#, esc(action), esc(label))
}

/// "3 min ago", "2 h ago", "5 d ago".
pub fn ago(now: i64, then: Option<i64>) -> String {
    let Some(t) = then else { return "never".into() };
    let d = (now - t).max(0);
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86400 {
        format!("{} h ago", d / 3600)
    } else {
        format!("{} d ago", d / 86400)
    }
}

/// Time left, rounded up, so a 48-hour invite reads "in 2 d" until it has under 2 days left, and
/// hours are shown below 2 days.
pub fn until(now: i64, then: i64) -> String {
    let d = (then - now).max(0);
    let up = |unit: i64| (d + unit - 1) / unit;
    if d < 3600 {
        format!("in {} min", up(60))
    } else if d <= 2 * 86400 - 3600 {
        format!("in {} h", up(3600))
    } else {
        format!("in {} d", up(86400))
    }
}

pub fn bytes(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[i]) }
}

/// UTC "YYYY-MM-DD HH:MM".
pub fn when(unix: i64) -> String {
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_and_formats() {
        assert_eq!(esc("<a href=\"x\">'&"), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(when(0), "1970-01-01 00:00");
        assert_eq!(when(951_825_600), "2000-02-29 12:00");
        assert_eq!(ago(1000, Some(1000 - 7200)), "2 h ago");
        assert_eq!(ago(1000, None), "never");
        // A 48-hour invite a minute later still reads 2 days; under that, hours.
        assert_eq!(until(0, 48 * 3600 - 60), "in 2 d");
        assert_eq!(until(0, 47 * 3600), "in 47 h");
        assert_eq!(until(0, 3600), "in 1 h");
        assert_eq!(until(0, 90), "in 2 min");
        assert_eq!(until(0, 7 * 86400 - 5), "in 7 d");
    }
}
