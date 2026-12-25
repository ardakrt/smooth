//! English is the source language; the key is the English text itself.
use crate::config::Lang;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static LANGUAGE: AtomicU8 = AtomicU8::new(Lang::En as u8);

pub fn set_language(lang: Lang) {
    LANGUAGE.store(lang as u8, Ordering::Relaxed);
}

pub fn language() -> Lang {
    Lang::ALL[LANGUAGE.load(Ordering::Relaxed) as usize]
}

pub fn turkish() -> bool {
    language() == Lang::Tr
}

pub fn language_code() -> &'static str {
    match language() {
        Lang::Pl => "pl",
        Lang::Tr => "tr",
        _ => "en",
    }
}

type Table = HashMap<&'static str, &'static str>;
fn table(lang: Lang) -> Option<&'static Table> {
    static PL: OnceLock<Table> = OnceLock::new();
    static TR: OnceLock<Table> = OnceLock::new();
    let (cell, text) = match lang {
        Lang::Pl => (&PL, include_str!("pl.txt")),
        Lang::Tr => (&TR, include_str!("tr.txt")),
        _ => return None,
    };
    Some(cell.get_or_init(|| text.lines().filter_map(|l| l.split_once(" = ")).collect()))
}

pub fn tr(en: &'static str) -> &'static str {
    table(language()).and_then(|t| t.get(en).copied()).unwrap_or(en)
}
pub fn known(en: &str) -> bool {
    Lang::ALL.iter().filter_map(|&l| table(l)).all(|t| t.contains_key(en))
}

/// Turkish keeps the noun singular after a number.
pub fn plural(n: u64, one: &str, many: &str, pl: [&str; 3], tr: &str) -> String {
    let word = match language() {
        Lang::Tr => tr,
        Lang::Pl => match (n, n % 10, n % 100) {
            (1, ..) => pl[0],
            (_, 2..=4, t) if !(12..=14).contains(&t) => pl[1],
            _ => pl[2],
        },
        _ if n == 1 => one,
        _ => many,
    };
    format!("{n} {word}")
}

pub fn decimal(s: String) -> String {
    if matches!(language(), Lang::Pl | Lang::Tr) {
        s.replace('.', ",")
    } else {
        s
    }
}

pub fn percentage(value: impl std::fmt::Display) -> String {
    if turkish() {
        format!("%{value}")
    } else {
        format!("{value}%")
    }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_PL: [&str; 12] = ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];
const MONTHS_PL_NOM: [&str; 12] = ["Styczeń", "Luty", "Marzec", "Kwiecień", "Maj", "Czerwiec", "Lipiec", "Sierpień", "Wrzesień", "Październik", "Listopad", "Grudzień"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_PL: [&str; 7] = ["poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota", "niedziela"];
const SHORT_PL: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];

const MONTHS_TR: [&str; 12] = ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];
const DAYS_TR: [&str; 7] = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"];
const SHORT_TR: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];

pub fn weekday(w: usize) -> &'static str {
    match language() {
        Lang::Pl => DAYS_PL[w % 7],
        Lang::Tr => DAYS_TR[w % 7],
        _ => DAYS[w % 7],
    }
}
pub fn weekday_short(w: usize) -> &'static str {
    match language() {
        Lang::Pl => SHORT_PL[w % 7],
        Lang::Tr => SHORT_TR[w % 7],
        _ => &DAYS[w % 7][..3],
    }
}
pub fn month(m: u8) -> &'static str {
    let i = (m.max(1) as usize - 1) % 12;
    match language() {
        Lang::Pl => MONTHS_PL_NOM[i],
        Lang::Tr => MONTHS_TR[i],
        _ => MONTHS[i],
    }
}
/// Polish names of days are written small, but not at the beginning of a line.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some('i') if turkish() => format!("İ{}", c.as_str()),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
/// `Thursday, December 24` / `czwartek, 24 grudnia`.
pub fn long_date(d: crate::date::Date) -> String {
    let i = (d.m.max(1) as usize - 1) % 12;
    match language() {
        Lang::Pl => format!("{}, {} {}", weekday(d.weekday()), d.d, MONTHS_PL[i]),
        Lang::Tr => format!("{} {} {}", d.d, MONTHS_TR[i], weekday(d.weekday())),
        _ => format!("{}, {} {}", weekday(d.weekday()), MONTHS[i], d.d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translations_match() {
        let pl = table(Lang::Pl).unwrap();
        let tr = table(Lang::Tr).unwrap();
        assert_eq!(tr.len(), include_str!("tr.txt").lines().count());
        assert_eq!(tr.len(), pl.len());
        for (&key, &text) in tr {
            assert!(pl.contains_key(key) && !text.trim().is_empty(), "{key}");
            assert_eq!(key.matches("{}").count(), text.matches("{}").count(), "{key}");
        }
    }
}
