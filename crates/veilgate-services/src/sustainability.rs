use serde_json::{Value, json};
use veilgate_config::settings::Settings;

pub fn estimate(settings: &Settings, local_tokens: f64, local_generation_ms: f64) -> Value {
    let cloud_wh = local_tokens / 1000.0 * settings.cloud_wh_per_1k_tokens;
    let local_wh = local_generation_ms / 3_600_000.0 * settings.local_device_watts;
    let saved_wh = cloud_wh - local_wh;
    json!({
        "local_tokens": local_tokens,
        "cloud_energy_wh": cloud_wh,
        "local_energy_wh": local_wh,
        "energy_saved_wh": saved_wh,
        "co2_saved_g": saved_wh * settings.grid_kg_co2_per_kwh,
        "cloud_wh_per_1k_tokens": settings.cloud_wh_per_1k_tokens,
        "local_device_watts": settings.local_device_watts,
        "grid_kg_co2_per_kwh": settings.grid_kg_co2_per_kwh,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_answers_are_weighed_against_the_cloud_estimate() {
        let settings = Settings {
            cloud_wh_per_1k_tokens: 0.6,
            local_device_watts: 36.0,
            grid_kg_co2_per_kwh: 0.5,
            ..Settings::default()
        };

        let result = estimate(&settings, 10_000.0, 300_000.0);

        assert_eq!(result["cloud_energy_wh"], json!(6.0));
        assert_eq!(result["local_energy_wh"], json!(3.0));
        assert_eq!(result["energy_saved_wh"], json!(3.0));
        assert_eq!(result["co2_saved_g"], json!(1.5));
    }
}
