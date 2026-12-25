//! Run in a separate process: switching the UI language changes all threads.
use smooth_core::{
    config::Lang,
    date::{clock, exact, span, Date},
    i18n::*,
    quickadd,
};

#[test]
fn switching_languages() {
    let files = |n| plural(n, "file", "files", ["plik", "pliki", "plików"], "dosya");
    let day = Date::new(2026, 12, 24);
    assert_eq!((files(1), files(2)), ("1 file".into(), "2 files".into()));
    set_language(Lang::Pl);
    assert_eq!((0..7).map(|d| capital(weekday(d))).collect::<String>(), "PoniedziałekWtorekŚrodaCzwartekPiątekSobotaNiedziela");
    assert_eq!([files(1), files(3), files(5), files(12), files(22)], ["1 plik", "3 pliki", "5 plików", "12 plików", "22 pliki"].map(String::from));
    assert_eq!(long_date(day), "czwartek, 24 grudnia");
    assert_eq!(tr("Language"), "Język");
    set_language(Lang::Tr);
    assert_eq!(language_code(), "tr");
    assert_eq!(tr("Language"), "Dil");
    assert_eq!(tr("Unknown key"), "Unknown key");
    assert_eq!([files(0), files(1), files(22)], ["0 dosya", "1 dosya", "22 dosya"].map(String::from));
    assert_eq!(long_date(day), "24 Aralık Perşembe");
    assert_eq!(weekday_short(2), "Çar");
    assert_eq!(capital("izmir"), "İzmir");
    assert_eq!(month(8), "Ağustos");
    assert_eq!(percentage(decimal("5.2".into())), "%5,2");
    assert_eq!(span(3600), "1 sa");
    assert_eq!(span(86400), "1 gün");
    assert_eq!(span(5400), "1 sa 30 dk");
    assert_eq!(exact(90), "1 dk 30 sn");
    assert_eq!(clock(13 * 60 + 5, false), "ÖS 1:05");
    assert_eq!(quickadd::parse("Eski telefonu sat", day).map(|e| (e.title, e.day, e.minutes)), Some(("Eski telefonu sat".into(), day, None)));
    assert_eq!(quickadd::parse("Telefonu sat 15:00", day).map(|e| (e.title, e.day, e.minutes)), Some(("Telefonu sat".into(), day, Some(900))));
    assert_eq!(quickadd::parse("Sunumu sun 14:00", day).map(|e| (e.title, e.day, e.minutes)), Some(("Sunumu sun".into(), day, Some(840))));
    set_language(Lang::En);
    assert_eq!(long_date(day), "Thursday, December 24");
    assert_eq!(tr("Language"), "Language");
}
