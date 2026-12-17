use ardia_ui::icon_picker::symbols::SymbolWeight;
use ardia_ui::primitives::symbol_glyphs::MaskSeed;

use super::WARM_LIMIT;

fn seed_weight(value: u64) -> Option<SymbolWeight> {
    [
        SymbolWeight::Regular,
        SymbolWeight::Medium,
        SymbolWeight::Semibold,
        SymbolWeight::Bold,
    ]
    .into_iter()
    .find(|weight| u64::from(weight.value()) == value)
}

pub fn parse_warm_seeds(bytes: &[u8]) -> Vec<MaskSeed> {
    let Ok(serde_json::Value::Array(rows)) = serde_json::from_slice(bytes) else {
        return Vec::new();
    };
    rows.iter()
        .take(WARM_LIMIT)
        .filter_map(|row| {
            let [name, point, weight, scale, fit] = row.as_array()?.as_slice() else {
                return None;
            };
            let number = |value: &serde_json::Value| {
                value
                    .as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite() && *n > 0.0 && *n <= 512.0)
            };
            let name = name
                .as_str()
                .filter(|name| !name.is_empty() && name.len() <= 128)?;
            Some(MaskSeed {
                name: name.to_owned(),
                point_size: number(point)?,
                weight: seed_weight(weight.as_u64()?)?,
                scale: number(scale).filter(|scale| *scale <= 8.0)?,
                fit: number(fit).filter(|fit| *fit <= 1.0)?,
            })
        })
        .collect()
}

pub fn warm_seeds_json(seeds: &[MaskSeed]) -> Vec<u8> {
    let rows: Vec<serde_json::Value> = seeds
        .iter()
        .map(|seed| {
            serde_json::json!([
                seed.name,
                seed.point_size,
                seed.weight.value(),
                seed.scale,
                seed.fit
            ])
        })
        .collect();
    serde_json::to_vec(&rows).unwrap_or_default()
}
