//! The same badges Explorer exposes on its taskbar buttons. Never infer
//! unread messages from window titles, tray icon colours or old toasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Count(u32),
    MoreThan(u32),
    Dot,
}

impl Badge {
    pub fn label(self) -> String {
        match self {
            Self::Count(n) if n > 99 => "99+".into(),
            Self::Count(n) => n.to_string(),
            Self::MoreThan(n) => format!("{}+", n.min(99)),
            Self::Dot => String::new(),
        }
    }
}

/// Some buttons also use HelpText for a download, playback or build progress.
/// Only recognise a bare count or a message/notification description.
pub fn from_hint(hint: &str) -> Option<Badge> {
    let hint = hint.trim();
    if hint.is_empty() {
        return None;
    }
    let text: String = hint.chars().map(crate::search::fold).collect();
    if ["no unread", "no new", "okunmamis mesaj yok", "okunmamis ileti yok", "brak nieprzeczytanych"].iter().any(|s| text.contains(s)) {
        return None;
    }
    let unread = [
        "unread",
        "new message",
        "new notification",
        "new activity",
        "mention",
        "okunmamis",
        "yeni mesaj",
        "yeni bildirim",
        "yeni ileti",
        "yeni etkinlik",
        "nieprzeczytan",
        "nowa wiadomosc",
        "nowe wiadomosci",
        "nowe powiadomien",
    ]
    .iter()
    .any(|s| text.contains(s));
    let bare = text.trim_end_matches('+').bytes().all(|b| b.is_ascii_digit());
    let counted = ["notification", "bildirim", "powiadomien", "messages", "mesaj", "wiadomos"].iter().any(|s| text.contains(s));
    if !unread && !bare && !counted {
        return None;
    }
    let mut numbers = text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    match numbers.next() {
        Some(n) if numbers.next().is_none() => {
            let n = n.parse::<u32>().ok()?;
            if n == 0 {
                None
            } else if text.contains(&format!("{n}+")) {
                Some(Badge::MoreThan(n))
            } else {
                Some(Badge::Count(n))
            }
        }
        _ if unread => Some(Badge::Dot),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badges {
    pub disabled: bool,
    pub buttons: Vec<(String, Badge)>,
}

impl Badges {
    pub fn get(&self, id: &str) -> Option<Badge> {
        if self.disabled || id.is_empty() {
            return None;
        }
        self.buttons.iter().find(|(key, _)| key.eq_ignore_ascii_case(id)).map(|(_, b)| *b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_hints() {
        for hint in ["7 Okunmamış Mesaj", "7 okunmamış mesaj", "7 unread messages", "Nieprzeczytane wiadomości: 7", "7 bildirim", "7"] {
            assert_eq!(from_hint(hint), Some(Badge::Count(7)), "{hint}");
        }
        for hint in ["Okunmamış mesajlar", "Unread messages", "Nieprzeczytane wiadomości"] {
            assert_eq!(from_hint(hint), Some(Badge::Dot));
        }
        for hint in ["", "0", "0 unread messages", "Okunmamış mesaj yok", "No unread messages", "Download 4.7 MB", "1 running window", "Telegram (7)", "39%"] {
            assert_eq!(from_hint(hint), None, "{hint}");
        }
        assert_eq!(from_hint("1468 Okunmamış Mesaj").unwrap().label(), "99+");
        assert_eq!(from_hint("99+ unread messages"), Some(Badge::MoreThan(99)));
        assert_eq!(from_hint("9+ unread messages").unwrap().label(), "9+");
    }
    #[test]
    fn never_keep_cleared_or_disabled_badges() {
        let mut b = Badges::default();
        b.buttons.push(("App!One".into(), Badge::Count(9)));
        assert_eq!(b.get("app!one"), Some(Badge::Count(9)));
        assert_eq!(b.get("App!Other"), None);
        b.disabled = true;
        assert_eq!(b.get("App!One"), None);
        b.disabled = false;
        b.buttons.clear();
        assert_eq!(b.get("App!One"), None);
    }
}
