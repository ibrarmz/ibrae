//! Weather from Open-Meteo (no account, no API key). The user types a city in
//! Ajustes; its coordinates are stored in settings and are the only thing sent.
//!
//! A worker thread asks for the forecast every 15 minutes (or right away when
//! the place, units or switch change) and pushes it as a `weather` event, only
//! when something changed. Nothing touches the network while it is off or no
//! city is set.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{
        mpsc::{self, Sender},
        Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};

/// A city picked in Ajustes (stored in settings).
#[derive(Serialize, Deserialize, Clone, PartialEq, Default, Debug)]
#[serde(default)]
pub struct Place {
    /// "Monterrey"
    pub name: String,
    /// "Nuevo León, México": tells apart places with the same name.
    pub region: String,
    pub lat: f64,
    pub lon: f64,
}

/// Rain expected soon: when it starts (epoch ms) and how likely it is (%).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Rain {
    pub at: i64,
    pub prob: u32,
}

/// One slot of the forecast by hours (the next 12 h, every 2 h).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Hour {
    /// Epoch ms.
    pub at: i64,
    pub temp: Option<f64>,
    pub code: Option<u32>,
    pub is_day: bool,
    /// Chance of rain, %.
    pub prob: Option<u32>,
}

/// One of the next days (tomorrow on).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Day {
    /// Epoch ms of local midnight.
    pub at: i64,
    pub code: Option<u32>,
    pub max: Option<f64>,
    pub min: Option<f64>,
    pub prob: Option<u32>,
}

/// What the UI shows. Temperatures are already in the chosen units.
#[derive(Serialize, Clone, PartialEq, Default, Debug)]
pub struct Weather {
    pub place: String,
    pub temp: Option<f64>,
    /// WMO weather code (the UI turns it into words and an icon).
    pub code: Option<u32>,
    pub is_day: bool,
    pub max: Option<f64>,
    pub min: Option<f64>,
    /// Today's highest chance of rain, %.
    pub rain_prob: Option<u32>,
    pub rain: Option<Rain>,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    /// Epoch ms of the last good download (0 = never).
    pub updated: i64,
    /// Spanish, ready to show; None when the last download worked.
    pub error: Option<String>,
}

#[derive(Default)]
pub struct WeatherState {
    last: Mutex<Option<Weather>>,
    tx: Mutex<Option<Sender<()>>>,
}

const EVERY: Duration = Duration::from_secs(15 * 60);
/// Look this far ahead for rain, and warn from this chance up.
const RAIN_AHEAD_MS: i64 = 45 * 60_000;
const RAIN_MIN_PROB: u32 = 60;
/// mm in 15 minutes that count as rain (less is drizzle the model is unsure of).
const RAIN_MIN_MM: f64 = 0.2;

pub fn start(app: AppHandle) {
    let (tx, rx) = mpsc::channel();
    *app.state::<WeatherState>().tx.lock().unwrap() = Some(tx);
    thread::spawn(move || loop {
        refresh(&app);
        let _ = rx.recv_timeout(EVERY);
        // Several changes in a row (place + units…): one refresh.
        thread::sleep(Duration::from_millis(200));
        while rx.try_recv().is_ok() {}
    });
}

/// Ask again now (the place, units or switch changed).
pub fn refresh_now(app: &AppHandle) {
    if let Some(tx) = app.state::<WeatherState>().tx.lock().unwrap().as_ref() {
        let _ = tx.send(());
    }
}

fn refresh(app: &AppHandle) {
    let s = crate::settings::get(app);
    let state = app.state::<WeatherState>();
    let next = match s.weather_place.filter(|_| s.weather) {
        None => None,
        Some(place) => {
            let prev = state.last.lock().unwrap().clone().filter(|w| w.place == place.name);
            Some(match fetch(&place, &s.weather_units) {
                Ok(body) => {
                    let mut w = parse(&body, now_ms());
                    w.place = place.name.clone();
                    w
                }
                // Keep showing the last good forecast, with the error for Ajustes.
                Err(e) => Weather { error: Some(e), place: place.name.clone(), ..prev.unwrap_or_default() },
            })
        }
    };
    let changed = {
        let mut last = state.last.lock().unwrap();
        let changed = *last != next;
        if changed {
            *last = next.clone();
        }
        changed
    };
    if changed {
        let _ = app.emit("weather", next);
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().new_agent()
}

fn fetch(place: &Place, units: &str) -> Result<Value, String> {
    let mut req = agent()
        .get("https://api.open-meteo.com/v1/forecast")
        .query("latitude", format!("{:.4}", place.lat))
        .query("longitude", format!("{:.4}", place.lon))
        .query("current", "temperature_2m,weather_code,is_day,precipitation")
        .query("minutely_15", "precipitation")
        .query("hourly", "precipitation_probability,temperature_2m,weather_code,is_day")
        .query("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max")
        .query("forecast_days", "4")
        .query("timezone", "auto")
        .query("timeformat", "unixtime");
    if units == "f" {
        req = req.query("temperature_unit", "fahrenheit");
    }
    json(req.call())
}

/// The answer as JSON, with Spanish errors (they go straight to the UI).
fn json(res: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, String> {
    let text = res
        .map_err(|_| "Sin conexión o Open-Meteo no responde".to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|_| "La descarga se cortó".to_string())?;
    serde_json::from_str(&text).map_err(|_| "Open-Meteo respondió algo inesperado".to_string())
}

/// Pull what the UI needs out of Open-Meteo's answer.
fn parse(body: &Value, now: i64) -> Weather {
    let cur = &body["current"];
    let num = |v: &Value| v.as_f64();
    let first = |key: &str| num(&body["daily"][key][0]);
    Weather {
        place: String::new(),
        temp: num(&cur["temperature_2m"]),
        code: cur["weather_code"].as_u64().map(|c| c as u32),
        is_day: cur["is_day"].as_u64() != Some(0),
        max: first("temperature_2m_max"),
        min: first("temperature_2m_min"),
        rain_prob: first("precipitation_probability_max").map(|p| p.round() as u32),
        rain: rain_soon(
            now,
            num(&cur["precipitation"]).unwrap_or(0.0),
            &series(&body["minutely_15"], "precipitation"),
            &series(&body["hourly"], "precipitation_probability"),
        ),
        hours: hours(&body["hourly"], now),
        days: days(&body["daily"]),
        updated: now,
        error: None,
    }
}

/// How many slots, and how far apart, in the forecast by hours.
const HOURS: usize = 6;
const HOURS_STEP: usize = 2;
const DAYS: usize = 3;

/// The next `HOURS` slots `HOURS_STEP` hours apart, from the first hour that
/// starts after now.
fn hours(block: &Value, now: i64) -> Vec<Hour> {
    let Some(times) = block["time"].as_array() else { return Vec::new() };
    let at = |i: usize, k: &str| block[k].get(i).cloned().unwrap_or(Value::Null);
    let Some(first) = times.iter().position(|t| t.as_i64().is_some_and(|t| t * 1000 > now)) else { return Vec::new() };
    (first..times.len())
        .step_by(HOURS_STEP)
        .take(HOURS)
        .map(|i| Hour {
            at: times[i].as_i64().unwrap_or(0) * 1000,
            temp: at(i, "temperature_2m").as_f64(),
            code: at(i, "weather_code").as_u64().map(|c| c as u32),
            is_day: at(i, "is_day").as_u64() != Some(0),
            prob: at(i, "precipitation_probability").as_f64().map(|p| p.round() as u32),
        })
        .collect()
}

/// Tomorrow and the `DAYS - 1` after it (index 0 is today).
fn days(block: &Value) -> Vec<Day> {
    let Some(times) = block["time"].as_array() else { return Vec::new() };
    let at = |i: usize, k: &str| block[k].get(i).cloned().unwrap_or(Value::Null);
    (1..times.len())
        .take(DAYS)
        .map(|i| Day {
            at: times[i].as_i64().unwrap_or(0) * 1000,
            code: at(i, "weather_code").as_u64().map(|c| c as u32),
            max: at(i, "temperature_2m_max").as_f64(),
            min: at(i, "temperature_2m_min").as_f64(),
            prob: at(i, "precipitation_probability_max").as_f64().map(|p| p.round() as u32),
        })
        .collect()
}

/// `(epoch ms, value)` pairs from one of Open-Meteo's time series.
fn series(block: &Value, key: &str) -> Vec<(i64, f64)> {
    let (Some(times), Some(vals)) = (block["time"].as_array(), block[key].as_array()) else {
        return Vec::new();
    };
    times
        .iter()
        .zip(vals)
        .filter_map(|(t, v)| Some((t.as_i64()? * 1000, v.as_f64()?)))
        .collect()
}

/// Rain starting within the next `RAIN_AHEAD_MS`, if it isn't raining already.
/// `minutely` is mm per 15-minute slot (start time), `hourly` the chance of
/// rain per hour (start time). Where the 15-minute data is missing, an hour
/// that is likely enough counts from its start.
fn rain_soon(now: i64, raining_mm: f64, minutely: &[(i64, f64)], hourly: &[(i64, f64)]) -> Option<Rain> {
    if raining_mm >= RAIN_MIN_MM {
        return None;
    }
    let prob_at = |t: i64| {
        hourly.iter().filter(|(h, _)| *h <= t && t < h + 3_600_000).map(|(_, p)| p.round() as u32).next()
    };
    let soon = |t: i64| t > now && t <= now + RAIN_AHEAD_MS;
    let at = if minutely.is_empty() {
        hourly.iter().find(|(h, p)| soon(*h) && p.round() as u32 >= RAIN_MIN_PROB).map(|(h, _)| *h)
    } else {
        minutely.iter().find(|(t, mm)| soon(*t) && *mm >= RAIN_MIN_MM).map(|(t, _)| *t)
    }?;
    let prob = prob_at(at)?;
    (prob >= RAIN_MIN_PROB).then_some(Rain { at, prob })
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub async fn weather_snapshot(state: State<'_, WeatherState>) -> Result<Option<Weather>, ()> {
    Ok(state.last.lock().unwrap().clone())
}

/// Cities matching what the user typed, for Ajustes to pick from.
#[tauri::command]
pub async fn weather_search(query: String) -> Result<Vec<Place>, String> {
    let query = query.trim().to_string();
    if query.chars().count() < 2 {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let body = json(
            agent()
                .get("https://geocoding-api.open-meteo.com/v1/search")
                .query("name", &query)
                .query("count", "6")
                .query("language", "es")
                .query("format", "json")
                .call(),
        )?;
        Ok(places(&body))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn places(body: &Value) -> Vec<Place> {
    body["results"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|r| {
                    let region = [r["admin1"].as_str(), r["country"].as_str()]
                        .into_iter()
                        .flatten()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Some(Place {
                        name: r["name"].as_str()?.to_string(),
                        region,
                        lat: r["latitude"].as_f64()?,
                        lon: r["longitude"].as_f64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000_000;
    const MIN: i64 = 60_000;

    #[test]
    fn rain_from_the_15_minute_data() {
        let minutely = [(NOW - 5 * MIN, 0.0), (NOW + 10 * MIN, 0.0), (NOW + 25 * MIN, 0.8), (NOW + 40 * MIN, 1.2)];
        let hourly = [(NOW - 30 * MIN, 80.0)];
        assert_eq!(rain_soon(NOW, 0.0, &minutely, &hourly), Some(Rain { at: NOW + 25 * MIN, prob: 80 }));
    }

    #[test]
    fn no_warning_when_unlikely_already_raining_or_too_far() {
        let minutely = [(NOW + 25 * MIN, 0.8)];
        assert_eq!(rain_soon(NOW, 0.0, &minutely, &[(NOW - 30 * MIN, 40.0)]), None);
        assert_eq!(rain_soon(NOW, 1.0, &minutely, &[(NOW - 30 * MIN, 90.0)]), None);
        assert_eq!(rain_soon(NOW, 0.0, &[(NOW + 60 * MIN, 2.0)], &[(NOW + 30 * MIN, 90.0)]), None);
        // Drizzle under the threshold isn't rain.
        assert_eq!(rain_soon(NOW, 0.0, &[(NOW + 25 * MIN, 0.1)], &[(NOW - 30 * MIN, 90.0)]), None);
    }

    #[test]
    fn falls_back_to_the_hourly_chance() {
        let hourly = [(NOW - 30 * MIN, 20.0), (NOW + 30 * MIN, 70.0)];
        assert_eq!(rain_soon(NOW, 0.0, &[], &hourly), Some(Rain { at: NOW + 30 * MIN, prob: 70 }));
    }

    #[test]
    fn parses_open_meteo() {
        let s = NOW / 1000;
        let body = json!({
            "current": { "temperature_2m": 18.4, "weather_code": 2, "is_day": 1, "precipitation": 0.0 },
            "minutely_15": { "time": [s + 600, s + 1500], "precipitation": [0.0, 0.5] },
            "hourly": { "time": [s - 1800], "precipitation_probability": [75] },
            "daily": { "temperature_2m_max": [22.1, 20.0], "temperature_2m_min": [12.3, 11.0], "precipitation_probability_max": [75, 10] }
        });
        let w = parse(&body, NOW);
        assert_eq!(w.temp, Some(18.4));
        assert_eq!(w.code, Some(2));
        assert!(w.is_day);
        assert_eq!((w.max, w.min, w.rain_prob), (Some(22.1), Some(12.3), Some(75)));
        assert_eq!(w.rain, Some(Rain { at: NOW + 25 * MIN, prob: 75 }));
    }

    #[test]
    fn forecast_by_hours_and_days() {
        let h = 3600;
        let s = NOW / 1000;
        // Hourly from 2 h ago: the first slot is the next whole hour, then every 2 h.
        let times: Vec<i64> = (0..20).map(|i| s - 2 * h + i * h + 600).collect();
        let body = json!({
            "hourly": {
                "time": times,
                "temperature_2m": (0..20).map(|i| i as f64).collect::<Vec<_>>(),
                "weather_code": vec![3; 20],
                "is_day": (0..20).map(|i| if i < 6 { 1 } else { 0 }).collect::<Vec<_>>(),
                "precipitation_probability": vec![40; 20]
            },
            "daily": {
                "time": [s - 3 * h, s + 21 * h, s + 45 * h, s + 69 * h],
                "weather_code": [0, 61, 3, 95],
                "temperature_2m_max": [22.0, 19.5, 20.0, 18.0],
                "temperature_2m_min": [10.0, 9.0, 8.5, 7.0],
                "precipitation_probability_max": [5, 80, 20, 60]
            }
        });
        let hrs = hours(&body["hourly"], NOW);
        assert_eq!(hrs.len(), 6);
        assert_eq!(hrs[0].at, (times[2]) * 1000);
        assert_eq!(hrs.iter().map(|h| h.temp.unwrap()).collect::<Vec<_>>(), [2.0, 4.0, 6.0, 8.0, 10.0, 12.0]);
        assert!(hrs[0].is_day && !hrs[2].is_day);
        assert_eq!(hrs[0].prob, Some(40));
        let d = days(&body["daily"]);
        assert_eq!(d.len(), 3);
        assert_eq!((d[0].code, d[0].max, d[0].min, d[0].prob), (Some(61), Some(19.5), Some(9.0), Some(80)));
        assert_eq!(d[2].code, Some(95));
        // Missing blocks: empty, not a panic.
        assert!(hours(&json!({}), NOW).is_empty() && days(&json!({})).is_empty());
    }

    #[test]
    fn parses_places() {
        let body = json!({ "results": [
            { "name": "Monterrey", "latitude": 25.67, "longitude": -100.31, "admin1": "Nuevo León", "country": "México" },
            { "name": "Monterey", "latitude": 36.6, "longitude": -121.89, "country": "Estados Unidos" },
            { "name": "Sin coordenadas" }
        ]});
        let p = places(&body);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].region, "Nuevo León, México");
        assert_eq!(p[1].region, "Estados Unidos");
        assert!(places(&json!({})).is_empty());
    }
}
