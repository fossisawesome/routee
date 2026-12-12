//! The usage rings the phone shows. Same rules as `src/usage.ts` on the desktop: a 5h and a weekly
//! ring for each window with a budget, and the day's spend against its cap.

use routee_phone_core::proto::{RingItem, UsageTab};

use crate::config::Account;
use crate::store::AccountState;

fn tone(pct: Option<u8>) -> &'static str {
    match pct {
        Some(p) if p >= 100 => "err",
        Some(p) if p > 80 => "warn",
        _ => "ok",
    }
}

/// "$43.44", or "$1,000" when `whole` and there are no cents.
pub fn usd(n: f64, whole: bool) -> String {
    let v = if whole && n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n:.2}") };
    let (int, dec) = v.split_once('.').map_or((v.as_str(), None), |(i, d)| (i, Some(d)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}{}", dec.map(|d| format!(".{d}")).unwrap_or_default())
}

fn share(used: u64, budget: u64) -> Option<u8> {
    (budget > 0).then(|| ((used * 100) / budget).min(100) as u8)
}

/// The rings for `account` (the one the next turn uses) and the day's `spent` against `cap`.
pub fn rings(account: Option<(&Account, &AccountState)>, spent: f64, cap: f64, now: i64) -> Vec<RingItem> {
    let mut out = vec![];
    if let Some((a, s)) = account {
        let limit = s.limited_until.filter(|u| *u > now);
        let mut win = |label: &str, pct: Option<u8>, reset: i64| {
            let p = if limit.is_some() { Some(100) } else { pct };
            let Some(p) = p else { return };
            let reset = limit.unwrap_or(if reset > now { reset } else { 0 });
            out.push(RingItem { label: label.into(), pct: Some(p), text: format!("{p}%"), reset, tone: tone(Some(p)).into() });
        };
        win("5h", share(s.window_tokens, a.token_budget_5h), if s.window_start > 0 { s.window_start + 5 * 3600 } else { 0 });
        win("Week", share(s.week_tokens, a.token_budget_week), if s.week_start > 0 { s.week_start + 7 * 24 * 3600 } else { 0 });
    }
    if cap > 0.0 || spent > 0.0 {
        let pct = (cap > 0.0).then(|| ((spent / cap) * 100.0).clamp(0.0, 100.0) as u8);
        let text = if cap > 0.0 { format!("{}/{}", usd(spent, false), usd(cap, true)) } else { usd(spent, false) };
        out.push(RingItem { label: "Spend today".into(), pct, text, reset: 0, tone: tone(pct).into() });
    }
    out
}

/// One tab per enabled account, in failover order; the spend ring is on every tab.
pub fn tabs(cfg: &crate::config::Config, st: &crate::store::RuntimeState, now: i64) -> Vec<UsageTab> {
    let current = crate::accounts::pick(cfg, st).map(|a| a.id.clone());
    let (spent, cap) = (st.spent_today(), cfg.safety.max_day_usd);
    cfg.accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| {
            let s = st.accounts.get(&a.id).cloned().unwrap_or_default();
            UsageTab { name: a.name.clone(), active: current.as_deref() == Some(a.id.as_str()), rings: rings(Some((a, &s)), spent, cap, now) }
        })
        .collect()
}

/// The output-token log as the phone takes it: a source each, its days in date order, biggest source first.
pub fn token_sources(log: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>) -> Vec<routee_phone_core::proto::TokenSource> {
    use routee_phone_core::proto::{TokenDay, TokenSource};
    let mut out: Vec<(u64, TokenSource)> = log
        .iter()
        .map(|(name, days)| {
            let days: Vec<TokenDay> = days.iter().map(|(d, t)| TokenDay { day: d.clone(), tokens: *t }).collect();
            (days.iter().map(|d| d.tokens).sum(), TokenSource { name: name.clone(), days })
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    out.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_sources_are_biggest_first_with_days_in_order() {
        let mut log = std::collections::BTreeMap::new();
        log.insert("small".to_string(), [("2026-12-12".to_string(), 5u64)].into());
        log.insert("big".to_string(), [("2026-12-12".to_string(), 50u64), ("2026-12-01".to_string(), 1u64)].into());
        let s = token_sources(&log);
        assert_eq!(s.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["big", "small"]);
        assert_eq!(s[0].days.iter().map(|d| d.day.as_str()).collect::<Vec<_>>(), ["2026-12-01", "2026-12-12"]);
        assert!(token_sources(&Default::default()).is_empty());
    }

    fn acct(b5: u64, bw: u64) -> Account {
        Account { token_budget_5h: b5, token_budget_week: bw, ..Account::default() }
    }

    #[test]
    fn usd_groups_thousands() {
        assert_eq!(usd(43.44, false), "$43.44");
        assert_eq!(usd(1000.0, true), "$1,000");
        assert_eq!(usd(1234567.5, false), "$1,234,567.50");
    }

    #[test]
    fn windows_without_a_budget_are_left_out() {
        let s = AccountState { window_tokens: 10, ..Default::default() };
        assert!(rings(Some((&acct(0, 0), &s)), 0.0, 0.0, 1000).is_empty());
    }

    #[test]
    fn both_windows_show_their_share_and_reset() {
        let s = AccountState { window_start: 1000, window_tokens: 400, week_start: 1000, week_tokens: 100, ..Default::default() };
        let r = rings(Some((&acct(1000, 1000), &s)), 0.0, 0.0, 2000);
        assert_eq!(r.iter().map(|x| (x.label.as_str(), x.text.as_str(), x.reset)).collect::<Vec<_>>(), vec![("5h", "40%", 1000 + 5 * 3600), ("Week", "10%", 1000 + 7 * 86400)]);
    }

    #[test]
    fn a_limited_account_fills_both_rings_at_the_limit_reset() {
        let s = AccountState { limited_until: Some(5000), ..Default::default() };
        let r = rings(Some((&acct(1000, 1000), &s)), 0.0, 0.0, 1000);
        assert_eq!(r.iter().map(|x| (x.pct, x.reset, x.tone.as_str())).collect::<Vec<_>>(), vec![(Some(100), 5000, "err"), (Some(100), 5000, "err")]);
    }

    #[test]
    fn each_enabled_account_gets_a_tab_and_the_current_one_is_marked() {
        let mut cfg = crate::config::Config::default();
        let (mut a, mut b, mut off) = (acct(1000, 0), acct(1000, 0), acct(1000, 0));
        (a.id, a.name, b.id, b.name, off.id, off.enabled) = ("a".into(), "one".into(), "b".into(), "two".into(), "c".into(), false);
        cfg.accounts = vec![a, b, off];
        let mut st = crate::store::RuntimeState::default();
        st.active_account = Some("b".into());
        st.accounts.insert("b".into(), AccountState { window_tokens: 500, ..Default::default() });
        let t = tabs(&cfg, &st, 1000);
        assert_eq!(t.iter().map(|x| (x.name.as_str(), x.active)).collect::<Vec<_>>(), vec![("one", false), ("two", true)]);
        assert_eq!(t[0].rings[0].text, "0%");
        assert_eq!(t[1].rings[0].text, "50%");
    }

    #[test]
    fn spend_shows_over_the_cap_or_alone() {
        let r = rings(None, 43.44, 1000.0, 0);
        assert_eq!((r[0].text.as_str(), r[0].pct), ("$43.44/$1,000", Some(4)));
        let r = rings(None, 2.0, 0.0, 0);
        assert_eq!((r[0].text.as_str(), r[0].pct), ("$2.00", None));
        assert!(rings(None, 0.0, 0.0, 0).is_empty());
    }
}
