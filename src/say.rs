//! The few words shown under the small map when the shortcut marks nothing, or when something picked up can't be marked: why;
//! and what was marked by the game's list of pickups, where a wrong mark would stay. All of it
//! in the game's own language (the one its prompts are looked for in, tongue.rs). Up to 0.5.20 only the log said so, and the
//! player was left to wonder whether the press had come through (the owner, 26 Dec 2026).

use std::time::{Duration, Instant};

/// So long they stay.
const STAYS: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Say {
    /// It can't be marked: nobody knows whether it comes back, or the game sets no end to it (world.rs `Pin::loose`).
    Loose,
    /// Nothing that can be marked is beside the player.
    Nothing,
    /// Where the player is isn't known.
    Place,
    /// It is marked already.
    Already,
}

impl Say {
    /// In the game's language `code` (tongue.rs); in English for one it doesn't know.
    pub fn words(self, code: &str) -> &'static str {
        let [loose, nothing, place, already] = match code {
            "zh_CN" => ["无法标记：可能会再次出现", "这里没有可标记的东西", "未标记：无法确定你的位置", "已经标记过了"],
            "zh_TW" => ["無法標記：可能會再次出現", "這裡沒有可標記的東西", "未標記：無法確定你的位置", "已經標記過了"],
            "ko_KR" => ["표시할 수 없음: 다시 나타날 수 있음", "여기에는 표시할 것이 없음", "표시 안 됨: 현재 위치를 알 수 없음", "이미 표시됨"],
            "ja_JP" => ["マーク不可：また出現する可能性あり", "ここにマークできるものはありません", "マーク不可：現在地が不明です", "マーク済みです"],
            "vi_VN" => ["Không thể đánh dấu: có thể xuất hiện lại", "Không có gì để đánh dấu ở đây", "Chưa đánh dấu: không rõ vị trí của bạn", "Đã đánh dấu rồi"],
            "ru_RU" => ["Нельзя отметить: может появиться снова", "Здесь нечего отмечать", "Не отмечено: ваше место неизвестно", "Уже отмечено"],
            "de_DE" => ["Nicht abhakbar: kommt vielleicht wieder", "Hier gibt es nichts abzuhaken", "Nicht abgehakt: Standort unbekannt", "Schon abgehakt"],
            "fr_FR" => ["Impossible à cocher : peut réapparaître", "Rien à cocher ici", "Non coché : position inconnue", "Déjà coché"],
            "es_ES" => ["No se puede marcar: puede reaparecer", "Nada que marcar aquí", "Sin marcar: posición desconocida", "Ya está marcado"],
            "pt_PT" => ["Não dá para marcar: pode reaparecer", "Nada para marcar aqui", "Não marcado: posição desconhecida", "Já está marcado"],
            "id_ID" => ["Tidak bisa ditandai: mungkin muncul lagi", "Tidak ada yang bisa ditandai di sini", "Tidak ditandai: posisimu tidak diketahui", "Sudah ditandai"],
            "th_TH" => ["ทำเครื่องหมายไม่ได้: อาจกลับมาอีก", "ไม่มีอะไรให้ทำเครื่องหมายที่นี่", "ไม่ได้ทำเครื่องหมาย: ไม่ทราบตำแหน่ง", "ทำเครื่องหมายแล้ว"],
            _ => ["Can't be marked: it may come back", "Nothing to mark here", "Not marked: your place isn't known", "Already marked"],
        };
        match self {
            Say::Loose => loose,
            Say::Nothing => nothing,
            Say::Place => place,
            Say::Already => already,
        }
    }

    /// For the log.
    pub fn why(self) -> &'static str {
        match self {
            Say::Loose => "what the player is at, or has just picked up, can't be marked",
            Say::Nothing => "nothing to mark beside the player",
            Say::Place => "the player's place isn't known",
            Say::Already => "what the player is at is marked already",
        }
    }
}

/// Before the name of what was marked, in the game's language `code`.
pub fn marked(code: &str) -> &'static str {
    match code {
        "zh_CN" => "已标记：",
        "zh_TW" => "已標記：",
        "ko_KR" => "표시됨: ",
        "ja_JP" => "マーク済み：",
        "vi_VN" => "Đã đánh dấu: ",
        "ru_RU" => "Отмечено: ",
        "de_DE" => "Abgehakt: ",
        "fr_FR" => "Coché : ",
        "es_ES" | "pt_PT" => "Marcado: ",
        "id_ID" => "Ditandai: ",
        "th_TH" => "ทำเครื่องหมายแล้ว: ",
        _ => "Marked: ",
    }
}

/// What is said now, and since when.
#[derive(Default)]
pub struct Note(Option<(String, Instant)>);

impl Note {
    /// Said from `now` on, instead of what was said before.
    pub fn say(&mut self, what: Say, now: Instant) {
        self.put(|code| what.words(code).into(), now);
    }

    /// This was marked by itself. (The name as the map has it.)
    pub fn marked(&mut self, name: &str, now: Instant) {
        self.put(|code| format!("{}{name}", marked(code)), now);
    }

    fn put(&mut self, words: impl FnOnce(&str) -> String, now: Instant) {
        let code = crate::tongue::now();
        // (the drawing takes the letters Segoe UI lacks from Windows' font for this language)
        if alogs_sanctum::lang::code() != code {
            alogs_sanctum::lang::apply(&code, &code);
        }
        self.0 = Some((words(&code), now));
    }

    /// Something was marked after all: that is seen on the map.
    pub fn hush(&mut self) {
        self.0 = None;
    }

    pub fn now(&self, now: Instant) -> Option<&str> {
        self.0.as_ref().filter(|n| now.saturating_duration_since(n.1) < STAYS).map(|n| n.0.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Say; 4] = [Say::Loose, Say::Nothing, Say::Place, Say::Already];

    /// Every language of the game's has its own words, short enough for the line under the map.
    #[test]
    fn it_is_said_in_every_language() {
        for (code, name) in alogs_sanctum::lang::LANGUAGES {
            for s in ALL {
                let words = s.words(code);
                assert!(!words.is_empty() && words.chars().count() <= 42, "{name}: {words}");
                assert_eq!(words == s.words("en"), code == "en", "{name}: {words}");
            }
        }
        assert_eq!(Say::Nothing.words("xx"), Say::Nothing.words("en"));
    }

    #[test]
    fn it_goes_by_itself() {
        let t = Instant::now();
        let mut n = Note::default();
        assert_eq!(n.now(t), None);
        n.say(Say::Nothing, t);
        assert!(n.now(t + Duration::from_millis(3900)).is_some() && n.now(t + Duration::from_millis(4100)).is_none());
        n.hush();
        assert_eq!(n.now(t), None);
        n.marked("Simple Clay Pot", t);
        assert!(n.now(t).is_some_and(|s| s.ends_with("Simple Clay Pot") && s.len() > 17));
        for (code, name) in alogs_sanctum::lang::LANGUAGES {
            assert_eq!(marked(code) == marked("en"), code == "en", "{name}");
        }
    }
}
