//! What the phone's artifacts sheet shows: the long HTML and SVG blocks of a chat's replies and the
//! `.html`, `.svg` and `.md` files its agent wrote, found the way the desktop's cards (`src/artifacts.ts`)
//! find them. The phone names one by id; routee works the file out from the transcript, so the phone
//! can't ask for a path of its own.

use crate::store::Entry;
use routee_phone_core::proto::{b64_encode, ArtifactItem, Msg, ARTIFACT_LIST, UPLOAD_CHUNK};

/// Shorter blocks are read where they are, as on the desktop.
const LINES: usize = 15;

#[derive(Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: &'static str,
    pub name: String,
    pub code: String,
}

/// Where an artifact comes from.
#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    Block(Block),
    File(String),
}

/// The fenced code blocks of `text` with the language each names (CommonMark fences: three or more
/// backticks or tildes, closed by as many; one that is never closed runs to the end).
fn fences(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut open: Option<(char, usize, String, String)> = None;
    for line in text.lines() {
        let body = line.trim_start_matches(' ');
        let indented = line.len() - body.len() <= 3;
        match &mut open {
            None if indented => {
                let Some(ch) = body.chars().next().filter(|c| *c == '`' || *c == '~') else { continue };
                let run = body.chars().take_while(|c| *c == ch).count();
                let info = body[run..].trim();
                if run >= 3 && !(ch == '`' && info.contains('`')) {
                    let lang = info.split_whitespace().next().unwrap_or("").to_lowercase();
                    open = Some((ch, run, lang, String::new()));
                }
            }
            Some((ch, run, _, _)) if indented && body.starts_with(*ch) && body.trim_end().chars().all(|c| c == *ch) && body.trim_end().len() >= *run => {
                let (_, _, lang, code) = open.take().unwrap();
                out.push((lang, code));
            }
            Some((_, _, _, code)) => {
                code.push_str(line);
                code.push('\n');
            }
            None => {}
        }
    }
    if let Some((_, _, lang, code)) = open {
        out.push((lang, code));
    }
    out
}

/// The long HTML and SVG blocks of a reply, named by their `<title>`.
pub fn blocks_in(text: &str) -> Vec<Block> {
    if !text.contains("```") && !text.contains("~~~") {
        return vec![];
    }
    fences(text)
        .into_iter()
        .filter_map(|(lang, code)| {
            let kind = match lang.as_str() {
                "html" => "html",
                "svg" => "svg",
                _ => return None,
            };
            if code.trim_end().lines().count() < LINES {
                return None;
            }
            let title = title_of(&code);
            let name = title.filter(|t| !t.is_empty()).unwrap_or_else(|| if kind == "html" { "Page" } else { "Drawing" }.into());
            Some(Block { kind, name, code })
        })
        .collect()
}

/// The text of the first `<title>`, trimmed and cut to 60 characters.
fn title_of(code: &str) -> Option<String> {
    let lower = code.to_ascii_lowercase();
    let a = lower.find("<title")?;
    let from = a + lower[a..].find('>')? + 1;
    let to = from + lower[from..].find("</title>")?;
    Some(code[from..to].trim().chars().take(60).collect())
}

/// The documents a tool call wrote. Codex names several files in one edit.
pub fn files_in(tool: &str, input: &serde_json::Value) -> Vec<String> {
    let Some(path) = input.get("file_path").and_then(|p| p.as_str()) else { return vec![] };
    if !["Write", "Edit", "MultiEdit"].contains(&tool) {
        return vec![];
    }
    path.split(", ").filter(|p| document_kind(p).is_some()).map(String::from).collect()
}

pub fn document_kind(path: &str) -> Option<&'static str> {
    match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "html" => Some("html"),
        "svg" => Some("svg"),
        "md" => Some("md"),
        _ => None,
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or(path).to_string()
}

/// Every artifact of a chat, newest first: a page keeps only its latest version, a file is named
/// once however often it was written.
pub fn list(entries: &[Entry]) -> Vec<(ArtifactItem, Source)> {
    let mut out: Vec<(ArtifactItem, Source)> = vec![];
    for (n, e) in entries.iter().enumerate() {
        let mut found: Vec<(ArtifactItem, Source)> = vec![];
        match e {
            Entry::Assistant { text, .. } => {
                for (i, b) in blocks_in(text).into_iter().enumerate() {
                    found.push((ArtifactItem { id: format!("{n}:b{i}"), kind: b.kind.into(), name: b.name.clone() }, Source::Block(b)));
                }
            }
            Entry::ToolUse { name, input, .. } => {
                for (i, p) in files_in(name, input).into_iter().enumerate() {
                    let kind = document_kind(&p).unwrap_or("md").to_string();
                    found.push((ArtifactItem { id: format!("{n}:f{i}"), kind, name: file_name(&p) }, Source::File(p)));
                }
            }
            _ => {}
        }
        for (item, source) in found {
            out.retain(|(_, old)| match (old, &source) {
                (Source::File(a), Source::File(b)) => a != b,
                (Source::Block(a), Source::Block(b)) => !(a.kind == b.kind && a.name == b.name),
                _ => true,
            });
            out.push((item, source));
        }
    }
    out.reverse();
    out.truncate(ARTIFACT_LIST);
    out
}

pub fn list_msg(req: u64, session_id: &str, entries: &[Entry]) -> Msg {
    Msg::ArtifactList { req, session_id: session_id.into(), state: "ok".into(), items: list(entries).into_iter().map(|(i, _)| i).collect() }
}

pub fn gone_list(req: u64, session_id: &str) -> Msg {
    Msg::ArtifactList { req, session_id: session_id.into(), state: "gone".into(), items: vec![] }
}

pub fn gone_head(req: u64) -> Vec<Msg> {
    refusal(req, "gone", "That chat is gone.")
}

fn refusal(req: u64, state: &str, message: &str) -> Vec<Msg> {
    vec![Msg::ArtifactHead { req, state: state.into(), message: message.into(), kind: String::new(), name: String::new(), parts: 0, trusted: false }]
}

/// The answer to asking for artifact `id`: its head, then its bytes in parts that each fit a frame.
/// `read` opens a file of the chat's folder (see `artifacts::read_file`).
pub fn get_msgs(req: u64, entries: &[Entry], id: &str, trusted: bool, read: impl Fn(&str) -> anyhow::Result<String>) -> Vec<Msg> {
    let Some((item, source)) = list(entries).into_iter().find(|(i, _)| i.id == id) else {
        return refusal(req, "gone", "That page is gone.");
    };
    let body = match source {
        Source::Block(b) => b.code,
        Source::File(path) => match read(&path) {
            Ok(text) => text,
            Err(e) => return refusal(req, "error", &e.to_string()),
        },
    };
    if body.len() > crate::artifacts::MAX_BYTES {
        return refusal(req, "too_big", "Too big to preview (over 2 MB).");
    }
    let chunks: Vec<&[u8]> = body.as_bytes().chunks(UPLOAD_CHUNK).collect();
    let mut out = vec![Msg::ArtifactHead { req, state: "ok".into(), message: String::new(), kind: item.kind, name: item.name, parts: chunks.len() as u32, trusted }];
    out.extend(chunks.into_iter().enumerate().map(|(part, c)| Msg::ArtifactPart { req, part: part as u32, data: b64_encode(c) }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn long(tag: &str, title: &str) -> String {
        let body: String = (0..16).map(|i| format!("<p>{i}</p>\n")).collect();
        format!("here\n```{tag}\n<title>{title}</title>\n{body}```\nbye")
    }

    fn reply(text: &str) -> Entry {
        Entry::Assistant { text: text.into(), provider: "claude".into() }
    }

    fn wrote(tool: &str, path: &str) -> Entry {
        Entry::ToolUse { id: "t".into(), name: tool.into(), input: json!({ "file_path": path }), subagent: false }
    }

    #[test]
    fn a_long_html_or_svg_block_is_an_artifact_named_by_its_title() {
        let b = blocks_in(&long("html", "  Sales  "));
        assert_eq!((b.len(), b[0].kind, b[0].name.as_str()), (1, "html", "Sales"));
        assert!(blocks_in(&long("svg", "")).iter().all(|b| b.name == "Drawing"));
        assert_eq!(blocks_in(&long("html", &"x".repeat(90)))[0].name.chars().count(), 60);
        assert_eq!(blocks_in(&long("HTML title", "T"))[0].kind, "html");
    }

    #[test]
    fn short_blocks_other_languages_and_plain_text_are_not() {
        assert!(blocks_in("```html\n<p>hi</p>\n```").is_empty());
        assert!(blocks_in(&long("js", "x")).is_empty());
        assert!(blocks_in("no fences here").is_empty());
    }

    #[test]
    fn tilde_fences_longer_fences_and_unclosed_fences_count() {
        let body: String = (0..16).map(|i| format!("{i}\n")).collect();
        assert_eq!(blocks_in(&format!("~~~html\n{body}~~~\n")).len(), 1);
        // A fence of four holds a line of three.
        assert_eq!(blocks_in(&format!("````html\n{body}```\n{body}````\n")).len(), 1);
        assert_eq!(blocks_in(&format!("```html\n{body}")).len(), 1);
        assert!(blocks_in(&format!("    ```html\n{body}```")).is_empty());
    }

    #[test]
    fn written_documents_are_artifacts_other_files_and_tools_are_not() {
        assert_eq!(files_in("Write", &json!({ "file_path": "a/b.HTML" })), ["a/b.HTML"]);
        assert_eq!(files_in("Edit", &json!({ "file_path": "a.md, b.rs, c.svg" })), ["a.md", "c.svg"]);
        assert!(files_in("Write", &json!({ "file_path": "a.rs" })).is_empty());
        assert!(files_in("Read", &json!({ "file_path": "a.md" })).is_empty());
        assert!(files_in("Write", &json!({})).is_empty());
    }

    #[test]
    fn the_list_is_newest_first_and_keeps_one_of_each() {
        let entries = vec![
            reply(&long("html", "Sales")),
            wrote("Write", "notes.md"),
            reply(&long("html", "Sales")),
            wrote("Edit", "notes.md"),
            reply("plain"),
        ];
        let items: Vec<_> = list(&entries).into_iter().map(|(i, _)| (i.id, i.kind, i.name)).collect();
        assert_eq!(items, [("3:f0".into(), "md".into(), "notes.md".into()), ("2:b0".into(), "html".into(), "Sales".into())]);
    }

    #[test]
    fn the_list_names_at_most_fifty() {
        let entries: Vec<Entry> = (0..80).map(|i| wrote("Write", &format!("d{i}.md"))).collect();
        assert_eq!(list(&entries).len(), ARTIFACT_LIST);
        assert_eq!(list(&entries)[0].0.name, "d79.md");
    }

    #[test]
    fn a_page_comes_as_a_head_and_parts_that_join_back_and_fit_a_message() {
        let page = format!("```html\n{}```", "<p>é</p>\n".repeat(20_000));
        let entries = vec![reply(&page)];
        let msgs = get_msgs(7, &entries, "0:b0", true, |_| unreachable!());
        let Msg::ArtifactHead { state, parts, trusted, kind, .. } = &msgs[0] else { panic!("{:?}", msgs[0]) };
        assert_eq!((state.as_str(), kind.as_str(), *trusted, *parts as usize), ("ok", "html", true, msgs.len() - 1));
        assert!(*parts > 1);
        let mut joined = vec![];
        for (i, m) in msgs[1..].iter().enumerate() {
            let Msg::ArtifactPart { req, part, data } = m else { panic!() };
            assert_eq!((*req, *part as usize), (7, i));
            assert!(serde_json::to_string(m).unwrap().len() < 120_000);
            joined.extend(routee_phone_core::proto::b64_decode(data).unwrap());
        }
        assert_eq!(String::from_utf8(joined).unwrap(), "<p>é</p>\n".repeat(20_000));
    }

    #[test]
    fn a_file_is_read_through_the_folder_check_and_only_one_the_chat_wrote() {
        let entries = vec![wrote("Write", "docs/a.md")];
        let read = |p: &str| if p == "docs/a.md" { Ok("# hi".to_string()) } else { Err(anyhow::anyhow!("outside")) };
        let ok = get_msgs(1, &entries, "0:f0", false, read);
        assert!(matches!(&ok[0], Msg::ArtifactHead { state, trusted: false, parts: 1, .. } if state == "ok"));
        assert!(matches!(&ok[1], Msg::ArtifactPart { data, .. } if data == &b64_encode(b"# hi")));
        // An id that isn't in the transcript, such as one built to name another file, is refused.
        assert!(matches!(&get_msgs(1, &entries, "0:f1", true, read)[0], Msg::ArtifactHead { state, .. } if state == "gone"));
        let failing = |_: &str| -> anyhow::Result<String> { Err(anyhow::anyhow!("that file is outside this chat's folder")) };
        assert!(matches!(&get_msgs(1, &entries, "0:f0", true, failing)[0], Msg::ArtifactHead { state, message, .. } if state == "error" && message.contains("outside")));
    }

    #[test]
    fn a_page_over_two_megabytes_is_refused() {
        let entries = vec![reply(&format!("```html\n{}```", "x\n".repeat(crate::artifacts::MAX_BYTES / 2 + 10)))];
        assert!(matches!(&get_msgs(1, &entries, "0:b0", true, |_| unreachable!())[0], Msg::ArtifactHead { state, parts: 0, .. } if state == "too_big"));
    }
}
