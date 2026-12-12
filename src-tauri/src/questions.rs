//! Questions agents are waiting on (`ask_user_question`). The engine keeps them here, not in a
//! window, so a reloaded or reopened window shows them again, and the phone gets them when it
//! connects. Each is cleared once it is answered, dismissed or timed out.
//!
//! The rules for what a question may hold and what an answer is live in
//! `routee_phone_core::question`, shared with the phone.

use routee_phone_core::question::{self, Outcome, Question, Reply};
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::oneshot;

/// A question waiting, as windows and the phone see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Asked {
    pub request_id: String,
    pub session_id: String,
    pub questions: Vec<Question>,
    /// When it times out (unix seconds).
    pub expires: i64,
}

struct Waiting {
    asked: Asked,
    tx: oneshot::Sender<Outcome>,
}

/// The questions waiting, oldest first.
#[derive(Default)]
pub struct Questions {
    list: Mutex<Vec<Waiting>>,
}

impl Questions {
    /// Registers a question. The receiver gets how it ended.
    pub fn open(&self, session_id: &str, questions: Vec<Question>, timeout: Duration) -> (Asked, oneshot::Receiver<Outcome>) {
        let (tx, rx) = oneshot::channel();
        let asked = Asked {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            questions,
            expires: crate::store::now() + timeout.as_secs() as i64,
        };
        self.list.lock().unwrap().push(Waiting { asked: asked.clone(), tx });
        (asked, rx)
    }

    /// Takes the user's replies (None dismisses). Replies that don't answer every question leave
    /// it waiting and say why. Returns the session it belonged to.
    pub fn answer(&self, request_id: &str, replies: Option<&[Reply]>) -> Result<String, String> {
        let mut list = self.list.lock().unwrap();
        let i = list.iter().position(|w| w.asked.request_id == request_id).ok_or("That question isn't waiting any more.")?;
        let outcome = match replies {
            None => Outcome::Dismissed,
            Some(r) => Outcome::Answered(question::resolve(&list[i].asked.questions, r)?),
        };
        let w = list.remove(i);
        let _ = w.tx.send(outcome);
        Ok(w.asked.session_id)
    }

    /// Ends a question without the user (a timeout, a stopped turn). False when it already ended.
    pub fn close(&self, request_id: &str, outcome: Outcome) -> bool {
        let mut list = self.list.lock().unwrap();
        let Some(i) = list.iter().position(|w| w.asked.request_id == request_id) else { return false };
        let w = list.remove(i);
        let _ = w.tx.send(outcome);
        true
    }

    pub fn list(&self) -> Vec<Asked> {
        self.list.lock().unwrap().iter().map(|w| w.asked.clone()).collect()
    }

    pub fn of_session(&self, session_id: &str) -> Vec<String> {
        self.list.lock().unwrap().iter().filter(|w| w.asked.session_id == session_id).map(|w| w.asked.request_id.clone()).collect()
    }

    pub fn session_of(&self, request_id: &str) -> Option<String> {
        self.list.lock().unwrap().iter().find(|w| w.asked.request_id == request_id).map(|w| w.asked.session_id.clone())
    }
}

/// Asks and waits. `reachable`: a window is open or a phone is paired; otherwise the agent hears
/// at once that nobody can answer, instead of waiting out the timeout. `shown` runs once the
/// question is registered (to tell windows and phones); `ended` runs if it timed out.
pub async fn ask(
    qs: &Questions,
    session_id: &str,
    input: &serde_json::Value,
    reachable: bool,
    timeout: Duration,
    shown: impl FnOnce(&Asked),
    ended: impl FnOnce(&str),
) -> Result<Outcome, String> {
    let questions = question::parse(input)?;
    if !reachable {
        return Ok(Outcome::Unavailable(question::NO_USER.into()));
    }
    let (asked, rx) = qs.open(session_id, questions, timeout);
    shown(&asked);
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(outcome)) => Ok(outcome),
        // The sender went away without an answer: treat it as closed.
        Ok(Err(_)) => Ok(Outcome::Dismissed),
        Err(_) => {
            // An answer that lands just as time runs out still counts.
            if qs.close(&asked.request_id, Outcome::TimedOut) {
                ended(&asked.request_id);
            }
            Ok(Outcome::TimedOut)
        }
    }
}

/// Claude Code's own `AskUserQuestion` takes its answers through the approval it asks for: the
/// tool runs with `answers` added to its input. Anything but an answer is a denial whose message
/// is the same JSON the other runners get.
pub fn claude_reply(input: &serde_json::Value, outcome: &Outcome) -> serde_json::Value {
    match outcome {
        Outcome::Answered(a) => {
            let mut updated = input.clone();
            if let Some(o) = updated.as_object_mut() {
                o.insert("answers".into(), serde_json::json!(a));
            }
            serde_json::json!({ "behavior": "allow", "updatedInput": updated })
        }
        other => serde_json::json!({ "behavior": "deny", "message": other.to_json().to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn input() -> serde_json::Value {
        json!({"questions": [
            {"question": "Which database should we use?", "header": "Database", "multiSelect": false,
             "options": [{"label": "Postgres"}, {"label": "SQLite"}]}
        ]})
    }

    /// Asks in the background and hands back the question once it's showing.
    async fn asking(qs: &Arc<Questions>, timeout: Duration) -> (Asked, tokio::task::JoinHandle<Result<Outcome, String>>) {
        let (tx, rx) = oneshot::channel();
        let q = qs.clone();
        let task = tokio::spawn(async move {
            let mut tx = Some(tx);
            ask(&q, "s1", &input(), true, timeout, |a| { let _ = tx.take().unwrap().send(a.clone()); }, |_| {}).await
        });
        (rx.await.unwrap(), task)
    }

    #[tokio::test]
    async fn an_answer_reaches_the_agent_and_clears_the_question() {
        let qs = Arc::new(Questions::default());
        let (asked, task) = asking(&qs, Duration::from_secs(60)).await;
        assert_eq!(qs.list().len(), 1);
        assert_eq!(qs.session_of(&asked.request_id).as_deref(), Some("s1"));
        // Replies that answer nothing leave it waiting.
        assert!(qs.answer(&asked.request_id, Some(&[Reply::default()])).unwrap_err().contains("no answer"));
        assert_eq!(qs.list().len(), 1);
        let r = Reply { selected: vec!["SQLite".into()], text: String::new() };
        assert_eq!(qs.answer(&asked.request_id, Some(&[r])).unwrap(), "s1");
        let out = task.await.unwrap().unwrap();
        assert_eq!(out.to_json(), json!({"answers": {"Which database should we use?": "SQLite"}}));
        assert!(qs.list().is_empty());
        // Answering twice finds nothing.
        assert!(qs.answer(&asked.request_id, None).is_err());
    }

    #[tokio::test]
    async fn dismissing_tells_the_agent() {
        let qs = Arc::new(Questions::default());
        let (asked, task) = asking(&qs, Duration::from_secs(60)).await;
        qs.answer(&asked.request_id, None).unwrap();
        assert_eq!(task.await.unwrap().unwrap(), Outcome::Dismissed);
        assert!(qs.list().is_empty());
    }

    #[tokio::test]
    async fn an_unanswered_question_times_out_and_is_cleared() {
        let qs = Questions::default();
        let mut ended = None;
        let out = ask(&qs, "s1", &input(), true, Duration::from_millis(30), |_| {}, |id| ended = Some(id.to_string())).await.unwrap();
        assert_eq!(out, Outcome::TimedOut);
        assert_eq!(out.to_json(), json!({"timed_out": true}));
        assert!(ended.is_some(), "windows and phones are told it's gone");
        assert!(qs.list().is_empty());
    }

    #[tokio::test]
    async fn with_nobody_to_ask_it_returns_at_once() {
        let qs = Questions::default();
        let mut shown = false;
        let out = ask(&qs, "s1", &input(), false, Duration::from_secs(600), |_| shown = true, |_| {}).await.unwrap();
        assert_eq!(out.to_json(), json!({"unavailable": true, "reason": "no user connected"}));
        assert!(!shown && qs.list().is_empty());
    }

    #[tokio::test]
    async fn a_bad_call_is_refused_before_anyone_is_asked() {
        let qs = Questions::default();
        let err = ask(&qs, "s1", &json!({"questions": []}), true, Duration::from_secs(1), |_| panic!("shown"), |_| {}).await.unwrap_err();
        assert!(err.contains("1 to 4"));
    }

    #[tokio::test]
    async fn stopping_a_turn_closes_its_questions() {
        let qs = Arc::new(Questions::default());
        let (asked, task) = asking(&qs, Duration::from_secs(60)).await;
        assert_eq!(qs.of_session("s1"), vec![asked.request_id.clone()]);
        assert!(qs.close(&asked.request_id, Outcome::Dismissed));
        assert!(!qs.close(&asked.request_id, Outcome::Dismissed));
        assert_eq!(task.await.unwrap().unwrap(), Outcome::Dismissed);
    }

    #[test]
    fn claude_gets_answers_in_its_input_and_anything_else_as_a_denial() {
        let mut a = std::collections::BTreeMap::new();
        a.insert("Which database should we use?".to_string(), "SQLite".to_string());
        let r = claude_reply(&input(), &Outcome::Answered(a));
        assert_eq!(r["behavior"], "allow");
        assert_eq!(r["updatedInput"]["answers"]["Which database should we use?"], "SQLite");
        assert_eq!(r["updatedInput"]["questions"], input()["questions"]);
        let r = claude_reply(&input(), &Outcome::Dismissed);
        assert_eq!(r, json!({"behavior": "deny", "message": "{\"dismissed\":true}"}));
    }
}
