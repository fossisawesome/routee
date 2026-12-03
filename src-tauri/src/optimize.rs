//! Experimental token saver: trims filler from prompts and asks for terse replies.
//! Code blocks and inline code are never touched.

/// Phrases that carry no instruction. Matched case-insensitively at word boundaries.
const FILLER: &[&str] = &[
    "hey there", "hi there", "hello", "hey", "hi claude", "hi",
    "could you please", "can you please", "would you please", "could you", "can you", "would you",
    "would you mind", "i was wondering if you could", "i was wondering if", "i would like you to", "i'd like you to",
    "i want you to", "i need you to", "please", "kindly", "if possible", "if you can",
    "thank you so much", "thanks so much", "thank you", "thanks a lot", "thanks in advance", "thanks", "much appreciated",
    "basically", "actually", "literally", "just", "really", "very", "simply", "kind of", "sort of",
    "i think that", "i think", "i guess", "you know", "as you know", "for me",
];

pub const TERSE_SYSTEM_PROMPT: &str = "Token-saving mode is on. Reply tersely, caveman style: no greetings, no restating the task, \
no summary of what you did unless asked, no filler. Fragments are fine. Keep code, commands, paths and exact error \
messages complete and correct. Never trade correctness for brevity.";

fn compress_prose(text: &str) -> String {
    let mut s = format!(" {text} ");
    for f in FILLER {
        let re = regex::RegexBuilder::new(&format!(r"(^|[\s,.;:!?(]){}([\s,.;:!?)]|$)", regex::escape(f)))
            .case_insensitive(true)
            .build()
            .unwrap();
        // Repeat so adjacent matches sharing a boundary all go.
        loop {
            let next = re.replace_all(&s, "$1$2").into_owned();
            if next == s {
                break;
            }
            s = next;
        }
    }
    let s = regex::Regex::new(r"[ \t]{2,}").unwrap().replace_all(&s, " ");
    let s = regex::Regex::new(r"\s+([,.;:!?])").unwrap().replace_all(&s, "$1");
    let s = regex::Regex::new(r"(^|\n)[ \t]*[,;:!.?]+[ \t]*").unwrap().replace_all(&s, "$1");
    let s = regex::Regex::new(r"[!?.]{2,}").unwrap().replace_all(&s, ".");
    s.trim().to_string()
}

/// Removes filler from prose while leaving fenced code and `inline code` untouched.
pub fn compress_prompt(prompt: &str) -> String {
    let mut out = String::new();
    for (i, part) in prompt.split("```").enumerate() {
        if i > 0 {
            out.push_str("```");
        }
        if i % 2 == 1 {
            out.push_str(part);
            continue;
        }
        for (j, seg) in part.split('`').enumerate() {
            if j > 0 {
                out.push('`');
            }
            if j % 2 == 1 {
                out.push_str(seg);
            } else {
                let lead = seg.len() - seg.trim_start().len();
                let trail = seg.len() - seg.trim_end().len();
                let body = compress_prose(seg);
                if !body.is_empty() || seg.trim().is_empty() {
                    out.push_str(&seg[..lead.min(1)]);
                    out.push_str(&body);
                    out.push_str(&seg[seg.len() - trail.min(1)..]);
                }
            }
        }
    }
    let out = out.trim().to_string();
    // Never return less than something meaningful.
    if out.chars().filter(|c| c.is_alphanumeric()).count() < 3 { prompt.trim().to_string() } else { out }
}

/// Rough token estimate (about four characters per token) for showing savings.
pub fn approx_tokens(s: &str) -> usize {
    s.chars().count().div_ceil(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_politeness_and_hedges() {
        let out = compress_prompt("Hey! Could you please just add a retry wrapper to the client? Thanks so much!!");
        assert!(!out.to_lowercase().contains("please"));
        assert!(!out.to_lowercase().contains("could you"));
        assert!(out.contains("add a retry wrapper to the client"));
    }

    #[test]
    fn leaves_code_alone() {
        let p = "please fix this:\n```rust\n// please just keep this comment\nlet x = 1;\n```\nthanks";
        let out = compress_prompt(p);
        assert!(out.contains("// please just keep this comment"));
        assert!(out.contains("let x = 1;"));
        assert!(!out.ends_with("thanks"));
    }

    #[test]
    fn leaves_inline_code_alone() {
        let out = compress_prompt("can you rename `just_value` to `value` please");
        assert!(out.contains("`just_value`"));
    }

    #[test]
    fn keeps_meaning_words() {
        let out = compress_prompt("this is very important: delete nothing");
        assert!(out.contains("important"));
        assert!(out.contains("delete nothing"));
    }

    #[test]
    fn never_empties_a_prompt() {
        assert_eq!(compress_prompt("thanks!"), "thanks!");
    }
}
