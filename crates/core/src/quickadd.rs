//! "Dentist tomorrow 3pm" / "Dentysta jutro 15:30" → a title, a day and maybe a time.
use crate::date::Date;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub day: Date,
    /// Minutes after midnight. `None` means a thing to do, not an appointment.
    pub minutes: Option<i64>,
}

const DAYS: [&[&str]; 7] = [
    &["monday", "mon", "poniedziałek", "poniedzialek", "pon", "pazartesi"],
    &["tuesday", "tue", "wtorek", "wt", "salı", "sali"],
    &["wednesday", "wed", "środa", "środę", "sroda", "srode", "śr", "çarşamba", "carsamba"],
    &["thursday", "thu", "czwartek", "czw", "perşembe", "persembe"],
    &["friday", "fri", "piątek", "piatek", "pt", "cuma"],
    &["saturday", "sat", "sobota", "sobotę", "sobote", "sob", "cumartesi"],
    &["sunday", "sun", "niedziela", "niedzielę", "niedziele", "nd", "pazar"],
];

fn fold_tr(s: &str) -> String {
    s.trim_matches([',', ';']).replace('İ', "i").to_lowercase()
}

fn weekday_of(low: &str) -> Option<usize> {
    if matches!(low, "sat" | "sun") && crate::i18n::turkish() {
        return None;
    }
    DAYS.iter().position(|n| n.contains(&low))
}

fn is_unit(tok: Option<&&str>) -> bool {
    tok.is_some_and(|s| matches!(fold_tr(s).as_str(), "sa" | "saat" | "dk" | "dakika" | "sn" | "saniye"))
}

fn is_kadar(tok: Option<&&str>) -> bool {
    tok.is_some_and(|s| fold_tr(s) == "kadar")
}

fn is_number(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
}

fn half_hour(tok: &str, next: Option<&&str>, next2: Option<&&str>, after_saat: bool) -> Option<i64> {
    let h = tok.parse::<i64>().ok().filter(|h| (0..24).contains(h))?;
    let ok = match fold_tr(next?).as_str() {
        "buçukta" | "bucukta" => true,
        "buçuğa" | "bucuga" => after_saat || is_kadar(next2),
        "buçuktan" | "bucuktan" => after_saat,
        "buçuk" | "bucuk" => after_saat && !is_unit(next2),
        _ => false,
    };
    ok.then_some(h * 60 + 30)
}

fn apply_tr_pm(words: &mut Vec<&str>, mut m: i64) -> i64 {
    let pm = if words.last().is_some_and(|w| matches!(fold_tr(w).as_str(), "akşam" | "aksam")) {
        words.pop();
        true
    } else if words.len() >= 2 && matches!(fold_tr(words[words.len() - 2]).as_str(), "öğleden" | "ogleden") && fold_tr(words[words.len() - 1]) == "sonra" {
        words.pop();
        words.pop();
        true
    } else {
        false
    };
    if pm && (1..=11).contains(&(m / 60)) {
        m += 12 * 60;
    }
    m
}

fn time(tok: &str, after_saat: bool, before_kadar: bool) -> Option<i64> {
    // Turkish clock suffixes: 15:30’da, 17:00'ye, 3'te.
    let (t, suffix) = match tok.split_once(['\'', '’']) {
        Some((t, end)) if !end.is_empty() && end.chars().all(char::is_alphabetic) => (t, Some(end)),
        _ => (tok, None),
    };
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b, Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b, Some(false))
    } else {
        (t, None)
    };
    let tr_case = suffix.is_some_and(|e| match e {
        "da" | "de" | "ta" | "te" => true,
        "a" | "e" | "ya" | "ye" => after_saat || before_kadar,
        "dan" | "den" | "tan" | "ten" => after_saat,
        _ => false,
    });
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        Some(_) => return None,
        None if pm.is_some() || tr_case || (after_saat && suffix.is_none()) => (body.parse().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) if (1..=12).contains(&h) => h % 12 + if p { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

pub fn parse(text: &str, today: Date) -> Option<Entry> {
    let mut day = today;
    let mut minutes = None;
    let mut words: Vec<&str> = Vec::new();
    let toks: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < toks.len() {
        let raw = toks[i];
        let low = fold_tr(raw);
        i += 1;
        if minutes.is_none() {
            // "3 pm"
            if let Some(next) = toks.get(i).map(|t| t.to_lowercase()).filter(|t| t == "pm" || t == "am") {
                if let Some(m) = time(&format!("{low}{next}"), false, false) {
                    minutes = Some(m);
                    i += 1;
                    drop_joiner(&mut words);
                    continue;
                }
            }
            let prev_num = words.len() >= 2 && is_number(words[words.len() - 2]);
            let after_saat = words.last().is_some_and(|w| w.eq_ignore_ascii_case("saat")) && !prev_num && !is_unit(toks.get(i));
            let matched = if let Some(m) = half_hour(&low, toks.get(i), toks.get(i + 1), after_saat) {
                i += 1;
                Some(m)
            } else {
                time(&low, after_saat, is_kadar(toks.get(i)))
            };
            if let Some(m) = matched {
                if after_saat {
                    words.pop();
                } else {
                    drop_joiner(&mut words);
                }
                minutes = Some(apply_tr_pm(&mut words, m));
                if is_kadar(toks.get(i)) {
                    i += 1;
                }
                continue;
            }
        }
        if day == today {
            let hit = match low.as_str() {
                "today" | "bugün" | "bugun" | "dzisiaj" | "dziś" | "dzis" => Some(today),
                "tomorrow" | "yarın" | "yarin" | "jutro" => Some(today.add(1)),
                "öbür" | "obur" if toks.get(i).is_some_and(|s| matches!(fold_tr(s).as_str(), "gün" | "gun")) => {
                    i += 1;
                    Some(today.add(2))
                }
                "haftaya" => {
                    if let Some(wd) = toks.get(i).and_then(|s| weekday_of(&fold_tr(s))) {
                        i += 1;
                        if toks.get(i).is_some_and(|s| matches!(fold_tr(s).as_str(), "günü" | "gunu")) {
                            i += 1;
                        }
                        Some(today.week_start(true).add(7 + wd as i64))
                    } else {
                        Some(today.add(7))
                    }
                }
                "pojutrze" => Some(today.add(2)),
                _ => weekday_of(&low).map(|wd| {
                    if toks.get(i).is_some_and(|s| matches!(fold_tr(s).as_str(), "günü" | "gunu")) {
                        i += 1;
                    }
                    let ahead = (wd as i64 - today.weekday() as i64).rem_euclid(7);
                    today.add(if ahead == 0 { 7 } else { ahead })
                }),
            };
            if let Some(d) = hit {
                day = d;
                drop_joiner(&mut words);
                continue;
            }
        }
        words.push(raw);
    }
    let title = words.join(" ").trim_matches([',', ' ']).to_string();
    (!title.is_empty()).then_some(Entry { title, day, minutes })
}

fn drop_joiner(words: &mut Vec<&str>) {
    if words.last().is_some_and(|w| ["at", "on", "o", "w", "we", "na", "@"].contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
}

/// `25`, `10m`, `1h 30m`, `90s`, `1:30` → seconds.
pub fn duration(text: &str) -> Option<i64> {
    let t = text.trim().replace('İ', "i").to_lowercase();
    if let Ok(m) = t.parse::<i64>() {
        return (1..=1440).contains(&m).then(|| m * 60);
    }
    if let Some((m, s)) = t.split_once(':') {
        let v = m.trim().parse::<i64>().ok()?.checked_mul(60)?.checked_add(s.trim().parse().ok()?)?;
        return (v > 0 && v <= DAY_MAX).then_some(v);
    }
    let (mut total, mut num) = (0i64, String::new());
    let mut unit = String::new();
    let mut flush = |num: &mut String, unit: &mut String| -> Option<()> {
        if num.is_empty() && unit.is_empty() {
            return Some(());
        }
        let k = match unit.as_str() {
            "h" | "hr" | "hour" | "hours" | "godz" | "g" | "sa" | "saat" => 3600,
            "m" | "min" | "mins" | "minutes" | "minut" | "dk" | "dakika" => 60,
            "s" | "sec" | "secs" | "sek" | "sn" | "saniye" => 1,
            _ => return None,
        };
        let secs = (num.replace(',', ".").parse::<f64>().ok()? * k as f64).round();
        if !(0.0..=DAY_MAX as f64).contains(&secs) {
            return None;
        }
        total = total.checked_add(secs as i64)?;
        num.clear();
        unit.clear();
        Some(())
    };
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !unit.is_empty() {
                flush(&mut num, &mut unit)?;
            }
            num.push(c);
        } else if matches!(c, '.' | ',') && !num.is_empty() && unit.is_empty() {
            // "1.5h", or "2,5 min" the way it is written in Polish and Turkish.
            num.push(c);
        } else if c.is_alphabetic() {
            unit.push(c);
        }
    }
    flush(&mut num, &mut unit)?;
    (total > 0 && total <= DAY_MAX).then_some(total)
}
const DAY_MAX: i64 = 86_400;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| parse(s, t).map(|e| (e.title, e.day, e.minutes));
        assert_eq!(p("Dentist 3pm"), Some(("Dentist".into(), t, Some(900))));
        assert_eq!(p("Dentist at 3 pm tomorrow"), Some(("Dentist".into(), t.add(1), Some(900))));
        assert_eq!(p("Dentysta jutro o 15:30"), Some(("Dentysta".into(), t.add(1), Some(930))));
        assert_eq!(p("Call Sam on Friday"), Some(("Call Sam".into(), t.add(1), None)));
        assert_eq!(p("Obiad w czwartek 12.00"), Some(("Obiad".into(), t.add(7), Some(720))));
        assert_eq!(p("Buy 2 tickets"), Some(("Buy 2 tickets".into(), t, None)));
        assert_eq!(p("15:00"), None);
        assert_eq!(p("  "), None);
    }
    #[test]
    fn turkish_entries() {
        let today = Date::new(2026, 12, 24); // Thursday
        let mon = Date::new(2026, 12, 21); // Monday
        let p = |s: &str| parse(s, today).map(|e| (e.title, e.day, e.minutes));
        let pm = |s: &str| parse(s, mon).map(|e| (e.title, e.day, e.minutes));
        assert_eq!(p("Yarın 15:30 dişçi"), Some(("dişçi".into(), today.add(1), Some(930))));
        assert_eq!(p("Bugün saat 14.00’te toplantı"), Some(("toplantı".into(), today, Some(840))));
        assert_eq!(p("saat 3'te toplantı"), Some(("toplantı".into(), today, Some(180))));
        assert_eq!(p("saat 15 toplantı"), Some(("toplantı".into(), today, Some(900))));
        assert_eq!(p("Saat 9 buçukta toplantı"), Some(("toplantı".into(), today, Some(570))));
        assert_eq!(p("Akşam 8'de yemek"), Some(("yemek".into(), today, Some(1200))));
        assert_eq!(p("Akşam saat 8 buçukta yemek"), Some(("yemek".into(), today, Some(1230))));
        assert_eq!(p("Öğleden sonra 3'te toplantı"), Some(("toplantı".into(), today, Some(900))));
        assert_eq!(p("Raporu 17:00'ye kadar gönder"), Some(("Raporu gönder".into(), today, Some(1020))));
        assert_eq!(p("Raporu 17'ye kadar gönder"), Some(("Raporu gönder".into(), today, Some(1020))));
        assert_eq!(p("Raporu 17 buçuğa kadar gönder"), Some(("Raporu gönder".into(), today, Some(1050))));
        assert_eq!(p("2 saat 15 dakika çalış"), Some(("2 saat 15 dakika çalış".into(), today, None)));
        assert_eq!(p("2 buçuk saat çalış"), Some(("2 buçuk saat çalış".into(), today, None)));
        assert_eq!(p("20'den fazla soru çöz"), Some(("20'den fazla soru çöz".into(), today, None)));
        assert_eq!(p("3'lü priz al"), Some(("3'lü priz al".into(), today, None)));
        assert_eq!(p("Ayın 15'inde toplantı"), Some(("Ayın 15'inde toplantı".into(), today, None)));
        assert_eq!(p("Cuma günü sınav"), Some(("sınav".into(), today.add(1), None)));
        assert_eq!(p("SALI 15:30'da İş görüşmesi"), Some(("İş görüşmesi".into(), today.add(5), Some(930))));
        assert_eq!(p("Pazartesi alışveriş"), Some(("alışveriş".into(), today.add(4), None)));
        assert_eq!(p("Öbür gün spor"), Some(("spor".into(), today.add(2), None)));
        assert_eq!(p("Yarin ilac al"), Some(("ilac al".into(), today.add(1), None)));
        assert_eq!(pm("haftaya salı sınav"), Some(("sınav".into(), Date::new(2026, 12, 29), None)));
        assert_eq!(p("haftaya cuma günü sınav"), Some(("sınav".into(), Date::new(2027, 1, 1), None)));
        assert_eq!(p("haftaya kontrol"), Some(("kontrol".into(), today.add(7), None)));
        assert_eq!(duration("1 sa 30 dk"), Some(5400));
        assert_eq!(duration("1,5 sa"), Some(5400));
        assert_eq!(duration("2,5 dk"), Some(150));
        assert_eq!(duration("1 saat 2 dakika 3 saniye"), Some(3723));
        assert_eq!(duration("90sn"), Some(90));
        assert_eq!(duration("10 DAKİKA"), Some(600));
    }
    #[test]
    fn durations() {
        for (s, v) in [
            ("25", 1500),
            ("10m", 600),
            ("1h 30m", 5400),
            ("1h30", 0),
            ("90s", 90),
            ("1:30", 90),
            ("5 min", 300),
            ("0", 0),
            ("abc", 0),
            ("99999999999999999999h", 0),
            ("1.5h", 5400),
            ("2,5 min", 150),
            ("0.5 h 10m", 2400),
            ("1..5h", 0),
            ("1.5", 0),
        ] {
            assert_eq!(duration(s).unwrap_or(0), v, "{s}");
        }
    }
}
