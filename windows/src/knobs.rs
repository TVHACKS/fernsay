//! The settings listed in shared/settings.json, with their defaults and limits. Android and the settings page read the same list.
use serde_json::Value;
use std::sync::OnceLock;

pub const LIST: &str = include_str!("../../shared/settings.json");
/// Accents were stored by name before they could be any color.
const NAMED: [(&str, &str); 4] = [("ember", "#ff6b3d"), ("mint", "#45e0a8"), ("amber", "#ffc44a"), ("white", "#ffffff")];

/// Every setting that Windows has.
pub fn items() -> &'static [Value] {
    static ITEMS: OnceLock<Vec<Value>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        let groups: Vec<Value> = serde_json::from_str(LIST).expect("shared/settings.json");
        groups.iter().flat_map(|g| g["items"].as_array().cloned().unwrap_or_default()).filter(|i| i["on"] != "phone").collect()
    })
}

/// The keys that can be the talk key: none that is needed for typing.
pub fn key_name(key: i64) -> Option<String> {
    Some(match key {
        0x14 => "Caps Lock",
        0xA3 => "Right Ctrl",
        0xA5 => "Right Alt",
        0x13 => "Pause",
        0x91 => "Scroll Lock",
        0x90 => "Num Lock",
        0x2D => "Insert",
        0x5D => "Menu key",
        0xB0 => "Next track",
        0xB1 => "Previous track",
        0xB2 => "Stop music",
        0xB3 => "Play or pause",
        0x70..=0x87 => return Some(format!("F{}", key - 0x6F)),
        _ => return None,
    }.to_string())
}

/// The value as it may be used: numbers go to the nearest allowed one. None when it makes no sense or the setting is unknown.
pub fn valid(id: &str, v: &Value) -> Option<Value> {
    let item = items().iter().find(|i| i["id"] == id)?;
    match item["type"].as_str()? {
        "number" => Some((v.as_f64()?.round() as i64).clamp(item["min"].as_i64()?, item["max"].as_i64()?).into()),
        "key" => v.as_i64().filter(|n| key_name(*n).is_some()).map(Into::into),
        "switch" => v.is_boolean().then(|| v.clone()),
        "pick" | "voice" => item["options"].as_array()?.iter().any(|o| o[0] == *v).then(|| v.clone()),
        "color" => {
            let c = v.as_str()?.to_lowercase();
            let c = NAMED.iter().find(|n| n.0 == c).map_or(c, |n| n.1.to_string());
            (c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())).then(|| c.into())
        }
        _ => v.as_str().filter(|s| s.chars().count() <= item["most"].as_u64().unwrap_or(500) as usize).map(Into::into),
    }
}

/// "#rrggbb" as red, green and blue from 0 to 1.
pub fn rgb(hex: &str) -> [f32; 3] {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    [16, 8, 0].map(|s| (n >> s & 0xFF) as f32 / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_is_sound() {
        let groups: Vec<Value> = serde_json::from_str(LIST).unwrap();
        let all: Vec<&Value> = groups.iter().flat_map(|g| g["items"].as_array().unwrap()).collect();
        let mut ids: Vec<&str> = all.iter().map(|i| i["id"].as_str().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        for i in items() {
            assert_eq!(valid(i["id"].as_str().unwrap(), &i["default"]).as_ref(), Some(&i["default"]), "{i}");
        }
    }

    #[test]
    fn bad_values_do_not_get_through() {
        assert_eq!(valid("hold", &json!(-5)), Some(json!(100)));
        assert_eq!(valid("hold", &json!(1e9)), Some(json!(1000)));
        assert_eq!(valid("accent", &json!("mint")), Some(json!("#45e0a8")));
        for (id, v) in [("hold", json!("250")), ("words", json!(1)), ("place", json!("middle")), ("accent", json!("#12345g")), ("accent", json!("#é2345")), ("key", json!(0)), ("key", json!(0x41)), ("nothing", json!(1)), ("token", json!("x".repeat(301)))] {
            assert_eq!(valid(id, &v), None, "{id}");
        }
        assert_eq!(rgb("#ff0033"), [1.0, 0.0, 0.2]);
    }
}
