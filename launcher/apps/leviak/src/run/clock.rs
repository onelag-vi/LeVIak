use std::time::{SystemTime, UNIX_EPOCH};

use crate::host::{Local, local};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

pub fn compact(at: i64) -> String {
    let Local { year, month, day, hour, minute, second, .. } = local(at);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

pub fn iso(at: i64) -> String {
    let Local { year, month, day, hour, minute, second, ahead } = local(at);
    let (sign, ahead) = (if ahead < 0 { '-' } else { '+' }, ahead.abs() / 60);
    let (hours, minutes) = (ahead / 60, ahead % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{hours:02}{minutes:02}")
}

/// "Dec 14" this year, "Dec 14, 2025" before it.
pub fn date(at: i64) -> String {
    let Local { year, month, day, .. } = local(at);
    let month = MONTHS[month - 1];
    if year == local(now()).year { format!("{month} {day}") } else { format!("{month} {day}, {year}") }
}

/// "28/12/2026" where the launcher speaks Portuguese, "Dec 28, 2026" elsewhere.
pub fn day(at: i64) -> String {
    let Local { year, month, day, .. } = local(at);
    if leviak_gui::lang::current() == "pt-BR" {
        format!("{day:02}/{month:02}/{year}")
    } else {
        format!("{} {day}, {year}", MONTHS[month - 1])
    }
}

/// [`day`] with the hour: "28/12/2026 14:31".
pub fn moment(at: i64) -> String {
    let Local { hour, minute, .. } = local(at);
    format!("{} {hour:02}:{minute:02}", day(at))
}

pub fn journal(at: i64) -> String {
    let Local { year, month, day, hour, minute, second, .. } = local(at);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_where_the_user_is() {
        // Noon of 2025-12-14 in UTC.
        let at = 1_765_713_600;
        let ahead = local(at).ahead;
        let there = at + ahead;
        let (hour, minute) = (there / 3600 % 24, there / 60 % 60);
        assert!(ahead.abs() <= 14 * 3600);
        let sign = if ahead < 0 { '-' } else { '+' };
        let offset = format!("{sign}{:02}{:02}", ahead.abs() / 3600, ahead.abs() / 60 % 60);
        let time = format!("{hour:02}:{minute:02}:00");
        assert!(iso(at).ends_with(&format!("T{time}{offset}")), "{}", iso(at));
        assert!(journal(at).starts_with("2025-12-1") && journal(at).ends_with(&time));
        assert_eq!(compact(at), journal(at).replace(['-', ':'], "").replace(' ', "-"));
        assert!(date(at).starts_with("Dec 1"));
        assert!((now() - at) > 0);
    }
}
