use dali2rust_contracts::msg::{ColorMode, PowerState};

use crate::http::types::HttpResponse;

pub fn write_json_array_items<T: serde::Serialize>(
    w: &mut dyn std::io::Write,
    items: impl IntoIterator<Item = T>,
) -> std::io::Result<()> {
    for (idx, item) in items.into_iter().enumerate() {
        if idx > 0 {
            w.write_all(b",")?;
        }
        serde_json::to_writer(&mut *w, &item)?;
    }
    Ok(())
}

pub(super) fn write_limited_list<T: serde::Serialize>(
    w: &mut dyn std::io::Write,
    limits: &impl serde::Serialize,
    diagnostic: Option<&str>,
    (name, items): (&str, impl IntoIterator<Item = T>),
) -> std::io::Result<()> {
    w.write_all(br#"{"limits":"#)?;
    serde_json::to_writer(&mut *w, limits)?;
    w.write_all(br#","diagnostic":"#)?;
    serde_json::to_writer(&mut *w, &diagnostic)?;
    w.write_all(b",\"")?;
    w.write_all(name.as_bytes())?;
    w.write_all(b"\":[")?;
    write_json_array_items(w, items)?;
    w.write_all(b"]}")
}

pub fn json_err(status: u16, code: &str) -> HttpResponse {
    HttpResponse::json(
        status,
        serde_json::json!({ "error": code })
            .to_string()
            .into_bytes(),
    )
}

pub fn parse_color_mode(s: &str) -> Option<ColorMode> {
    match s {
        "brightness" => Some(ColorMode::Brightness),
        "cct" => Some(ColorMode::Cct),
        "xy" => Some(ColorMode::Xy),
        "rgb" => Some(ColorMode::Rgb),
        "rgbwaf" => Some(ColorMode::Rgbwaf),
        "unknown" => Some(ColorMode::Unknown),
        _ => None,
    }
}

pub fn parse_power(s: &str) -> Option<PowerState> {
    match s {
        "on" => Some(PowerState::On),
        "off" => Some(PowerState::Off),
        "unknown" => Some(PowerState::Unknown),
        _ => None,
    }
}
