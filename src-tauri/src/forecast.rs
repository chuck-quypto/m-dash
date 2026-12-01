use crate::settings::Settings;
use serde_json::{json, Value};

struct Resource {
    key: Value,
    label: String,
    unit: &'static str,
    remaining: f64,
    consumed: f64,
    resets_at: Option<u64>,
    window_id: Option<Value>,
    duration_seconds: Option<u64>,
    blocked: bool,
}

pub(crate) fn deadline(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        let date = time::OffsetDateTime::parse(
            value.as_str()?,
            &time::format_description::well_known::Rfc3339,
        )
        .ok()?;
        date.unix_timestamp().try_into().ok()
    })
}

fn resources(snapshot: &Value) -> Vec<Resource> {
    let mut result = Vec::new();
    let period_end = deadline(&snapshot["periodEnd"]).or_else(|| deadline(&snapshot["resetsAt"]));
    if let Some(windows) = snapshot["windows"].as_array() {
        for window in windows {
            if let Some(remaining) = window["remainingPercent"]
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
            {
                result.push(Resource {
                    key: json!([
                        "quota",
                        window["id"],
                        window["resetsAt"],
                        window["durationMins"],
                        snapshot["plan"]
                    ]),
                    label: window["label"].as_str().unwrap_or("Allowance").to_string(),
                    unit: "percentage points",
                    remaining,
                    consumed: 100. - remaining,
                    resets_at: window["resetsAt"].as_u64(),
                    window_id: Some(window["id"].clone()),
                    blocked: window["blocked"] == true || snapshot["ordinaryUsageAllowed"] == false,
                    duration_seconds: window["durationMins"]
                        .as_u64()
                        .filter(|minutes| *minutes > 0)
                        .and_then(|minutes| minutes.checked_mul(60)),
                });
            }
        }
    }
    if let Some(credits) = snapshot["credits"].as_array() {
        for credit in credits {
            let balance = credit["balance"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|n| n.is_finite());
            if let Some(remaining) = balance.filter(|_| credit["unlimited"] != true) {
                let reset = deadline(&credit["resetsAt"])
                    .or_else(|| deadline(&credit["periodEnd"]))
                    .or(period_end);
                result.push(Resource {
                    key: json!([
                        "credit",
                        credit["id"],
                        snapshot["plan"],
                        snapshot["availableResets"],
                        reset
                    ]),
                    label: format!("{} credits", credit["label"].as_str().unwrap_or("Provider")),
                    unit: "credits",
                    remaining,
                    consumed: -remaining,
                    resets_at: reset,
                    window_id: None,
                    duration_seconds: None,
                    blocked: false,
                });
            }
        }
    }
    if let (Some(remaining), Some(consumed), Some(total)) = (
        snapshot["balanceUsd"].as_f64(),
        snapshot["totalUsageUsd"].as_f64(),
        snapshot["totalCreditsUsd"].as_f64(),
    ) {
        result.push(Resource {
            key: json!(["openrouter-usd", total, period_end]),
            label: "Prepaid balance".into(),
            unit: "USD",
            remaining,
            consumed,
            // Prepaid credit does not expire at the usage period end.
            resets_at: None,
            window_id: None,
            duration_seconds: None,
            blocked: false,
        });
    }
    if let Some(cents) = snapshot["prepaidCents"].as_f64() {
        result.push(Resource {
            key: json!(["grok-usd", snapshot["plan"], period_end]),
            label: "Prepaid balance".into(),
            unit: "USD",
            remaining: cents / 100.,
            consumed: -cents / 100.,
            // Prepaid credit does not expire at the usage period end.
            resets_at: None,
            window_id: None,
            duration_seconds: None,
            blocked: false,
        });
    }
    if let Some(remaining) = snapshot["remainingPercent"].as_f64() {
        result.push(Resource {
            key: json!(["grok-quota", snapshot["plan"], snapshot["periodEnd"]]),
            label: "Included allowance".into(),
            unit: "percentage points",
            remaining,
            consumed: 100. - remaining,
            resets_at: period_end,
            window_id: None,
            duration_seconds: None,
            blocked: false,
        });
    }
    result
}

// Readings of one resource, newest first, back to `max_age` seconds before `latest`. A gap over
// 15 minutes, a different resource key or a fall in consumption (reset, top-up, correction) ends the run.
fn samples(
    resource: &Resource,
    observations: &[Value],
    latest: u64,
    max_age: u64,
) -> Vec<(u64, f64)> {
    let mut samples = Vec::new();
    let mut newer_at = latest;
    let mut newer_consumed = resource.consumed;
    for observation in observations.iter().rev() {
        let Some(at) = observation["observedAt"].as_u64() else {
            break;
        };
        if at > latest {
            continue;
        }
        if latest - at > max_age || newer_at - at > 900 {
            break;
        }
        let Some(previous) = resources(observation)
            .into_iter()
            .find(|value| value.key == resource.key)
        else {
            break;
        };
        if previous.consumed > newer_consumed + 1e-9 {
            break;
        }
        samples.push((at, previous.consumed));
        newer_at = at;
        newer_consumed = previous.consumed;
    }
    samples
}

// Colors and markers for an allowance window, as agreed in issue #4. Amber ("warning") means the
// allowance may run out before its reset, red ("critical") that it will run out well before it, and
// "surge" that the last stretch ran far above the window's average on an otherwise healthy bar.
fn alert(
    resource: &Resource,
    observations: &[Value],
    latest: u64,
    settings: &Settings,
    result: &mut Value,
) {
    let remaining = resource.remaining;
    let mut level = if remaining < settings.critical_remaining_percent {
        2
    } else if remaining < settings.warning_remaining_percent {
        1
    } else {
        0
    };
    let mut reason = "low";
    let (Some(length), Some(reset)) = (resource.duration_seconds, resource.resets_at) else {
        set_alert(result, level, reason, None);
        return;
    };
    let seconds_left = reset.saturating_sub(latest);
    let elapsed = length.saturating_sub(seconds_left);
    // The average is meaningless early in a window, so pace rules wait for a tenth of it to pass.
    if seconds_left == 0 || elapsed < length.div_ceil(10) {
        set_alert(result, level, reason, None);
        return;
    }
    let left = seconds_left as f64;
    let average = resource.consumed.max(0.) / elapsed as f64;
    // Time left at the same average pace the pace alerts use, so the two can't disagree.
    let pace_runs_out = latest as f64 + remaining / average;
    if average > 0. && pace_runs_out < reset as f64 {
        result["paceRunsOutAt"] = json!(pace_runs_out.round());
    } else {
        result["paceLastsToReset"] = json!(true);
    }
    let projected = average * left;
    let unused = (remaining - projected).clamp(0., 100.);
    result["projectedRemainingPercent"] = json!(unused);
    set_targets(result, remaining, left);
    let pace = if projected > 2. * remaining {
        2
    } else if projected > remaining {
        1
    } else {
        0
    };
    let mut runs_out = None;
    if pace > 0 && pace >= level {
        level = pace;
        reason = "pace";
        runs_out = Some(pace_runs_out);
    }
    if level == 0 {
        // Recent pace: the last 30 minutes of a window up to five hours long, else the last 2 hours.
        let lookback = if length <= 5 * 3600 { 1800 } else { 7200 };
        let recent = samples(resource, observations, latest, lookback);
        if let Some(&(first_at, first_consumed)) = recent.last() {
            let span = latest - first_at;
            let used = resource.consumed - first_consumed;
            if recent.len() >= 3 && recent[0].0 == latest && span * 2 >= lookback && used >= 3. {
                let rate = used / span as f64;
                if rate >= 2. * average && rate * left > remaining {
                    reason = "surge";
                    runs_out = Some(latest as f64 + remaining / rate);
                    result["recentMinutes"] = json!(span / 60);
                    result["surgeRatio"] = if average > 0. {
                        json!(rate / average)
                    } else {
                        Value::Null
                    };
                    set_alert(result, 3, reason, runs_out);
                    return;
                }
            }
        }
    }
    result["underuseHint"] = json!(
        settings.show_underuse_hints
            && !resource.blocked
            && level == 0
            && left <= 0.6 * length as f64
            && unused > settings.underuse_threshold_percent
    );
    set_alert(result, level, reason, runs_out);
}

fn set_targets(result: &mut Value, remaining: f64, seconds_left: f64) {
    result["targetPerHour"] = json!(remaining.max(0.) / (seconds_left / 3600.));
    result["targetPerDay"] = json!(remaining.max(0.) / (seconds_left / 86400.));
}

fn set_alert(result: &mut Value, level: u8, reason: &str, runs_out: Option<f64>) {
    result["alert"] = match level {
        1 => json!("warning"),
        2 => json!("critical"),
        3 => json!("surge"),
        _ => Value::Null,
    };
    result["alertReason"] = if level == 0 {
        Value::Null
    } else {
        json!(reason)
    };
    result["runsOutAt"] = runs_out.map_or(Value::Null, |at| json!(at.round()));
}

pub fn estimate(snapshot: &Value, observations: &[Value], now: u64) -> Vec<Value> {
    estimate_with_settings(snapshot, observations, now, &Settings::default())
}

pub fn estimate_with_settings(
    snapshot: &Value,
    observations: &[Value],
    now: u64,
    settings: &Settings,
) -> Vec<Value> {
    let latest = snapshot["observedAt"].as_u64().unwrap_or(0);
    resources(snapshot).into_iter().map(|resource| {
        let mut result = json!({
            "label": resource.label, "unit": resource.unit, "windowId": resource.window_id,
            "observedAt": latest, "resetsAt": resource.resets_at,
            "perHour": null, "exhaustsAt": null, "resetBeforeExhaustion": false,
            "sampleCount": 0, "sampleMinutes": 0, "reason": "Need at least 3 comparable readings across 15 minutes.",
            "alert": null, "alertReason": null, "runsOutAt": null, "recentMinutes": null, "surgeRatio": null,
            "paceRunsOutAt": null, "paceLastsToReset": false, "projectedRemainingPercent": null,
            "targetPerDay": null, "targetPerHour": null, "underuseHint": false
        });
        if latest > now || now - latest > 360 {
            result["reason"] = json!("Latest reading is stale; refresh or resume activity.");
            return result;
        }
        if resource.resets_at.is_some_and(|reset| reset <= now) {
            result["reason"] = json!("The recorded reset has passed; waiting for a new window.");
            return result;
        }
        if resource.unit == "percentage points" {
            alert(&resource, observations, latest, settings, &mut result);
        } else if let Some(reset) = resource.resets_at {
            set_targets(&mut result, resource.remaining, (reset - latest) as f64);
        }
        let samples = samples(&resource, observations, latest, 6 * 3600);
        let Some(&(first_at, first_consumed)) = samples.last() else { return result };
        let elapsed = latest - first_at;
        result["sampleCount"] = json!(samples.len());
        result["sampleMinutes"] = json!(elapsed / 60);
        if samples.len() < 3 || elapsed < 900 || samples[0].0 != latest {
            return result;
        }
        let rate = (resource.consumed - first_consumed) * 3600. / elapsed as f64;
        if !rate.is_finite() || rate < 0. {
            return result;
        }
        result["perHour"] = json!(rate);
        if rate <= 1e-9 {
            result["reason"] = json!("No consumption observed in this interval.");
            return result;
        }
        let exhausts_at = latest as f64 + resource.remaining.max(0.) / rate * 3600.;
        // Very distant dates imply false precision and may exceed a platform's date range.
        if !exhausts_at.is_finite() || exhausts_at - latest as f64 > 366. * 86400. {
            result["reason"] = json!("At this pace, exhaustion is beyond one year; no date estimated.");
            return result;
        }
        result["exhaustsAt"] = json!(exhausts_at);
        result["resetBeforeExhaustion"] = json!(resource.resets_at.is_some_and(|reset| reset as f64 <= exhausts_at));
        result["reason"] = Value::Null;
        result
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quota(at: u64, left: f64, reset: u64) -> Value {
        json!({"observedAt":at,"plan":"pro","windows":[{"id":"weekly","label":"Weekly","durationMins":10080,"remainingPercent":left,"resetsAt":reset}]})
    }
    #[test]
    fn quota_rate_needs_time_and_comparable_windows_and_stops_at_reset() {
        let observations = vec![
            quota(1000, 80., 10000),
            quota(1600, 75., 10000),
            quota(2200, 70., 10000),
        ];
        let result = estimate(&observations[2], &observations, 2200);
        assert_eq!(result[0]["perHour"], 30.);
        assert_eq!(result[0]["exhaustsAt"], 10600.);
        assert_eq!(result[0]["resetBeforeExhaustion"], true);
        assert!(estimate(&observations[2], &observations[..2], 2200)[0]["perHour"].is_null());
        assert!(estimate(&observations[2], &observations, 2600)[0]["perHour"].is_null());
        let reset = quota(2300, 99., 20000);
        assert!(estimate(
            &reset,
            &[
                observations[0].clone(),
                observations[2].clone(),
                reset.clone()
            ],
            2300
        )[0]["perHour"]
            .is_null());
        let gap = quota(4200, 60., 10000);
        assert!(estimate(
            &gap,
            &[
                observations[0].clone(),
                observations[2].clone(),
                gap.clone()
            ],
            4200
        )[0]["perHour"]
            .is_null());
    }
    const WEEK: u64 = 7 * 86400;

    #[test]
    fn unused_allowance_and_target_use_the_whole_window_average() {
        // One day into a two-day window, 26 points spent. Another 26 leaves 48.
        let at = 86_400;
        let snapshot = json!({"observedAt":at,"windows":[{"id":"quota","durationMins":2880,
            "resetsAt":2*at,"remainingPercent":74.}]});
        let result = estimate(&snapshot, &[], at).remove(0);
        assert_eq!(result["projectedRemainingPercent"], 48.);
        assert_eq!(result["targetPerDay"], 74.);
        assert_eq!(result["targetPerHour"], 74. / 24.);
        assert_eq!(result["underuseHint"], true);
        assert!(result["alert"].is_null());
    }

    #[test]
    fn hints_wait_for_meaningful_elapsed_time_and_yield_to_alerts_and_preferences() {
        let custom = Settings {
            warning_remaining_percent: 40.,
            critical_remaining_percent: 15.,
            underuse_threshold_percent: 60.,
            ..Settings::default()
        };
        let read = |at, remaining, settings: &Settings| {
            estimate_with_settings(&quota(at, remaining, WEEK), &[], at, settings).remove(0)
        };
        assert!(read(WEEK / 10 - 1, 100., &custom)["targetPerDay"].is_null());
        assert_eq!(
            read(WEEK / 10, 100., &custom)["projectedRemainingPercent"],
            100.
        );
        assert_eq!(read(WEEK * 2 / 5 - 1, 100., &custom)["underuseHint"], false);
        assert_eq!(read(WEEK * 2 / 5, 100., &custom)["underuseHint"], true);
        assert_eq!(read(WEEK / 2, 80., &custom)["underuseHint"], false); // exactly 60% unused
        assert_eq!(read(WEEK / 2, 80.5, &custom)["underuseHint"], true);
        let hidden = Settings {
            show_underuse_hints: false,
            ..custom.clone()
        };
        assert_eq!(read(WEEK / 2, 100., &hidden)["underuseHint"], false);
        for (remaining, level) in [(14., "critical"), (15., "warning"), (39., "warning")] {
            let forecast = read(WEEK * 99 / 100, remaining, &custom);
            assert_eq!(forecast["alert"], level);
            assert_eq!(forecast["alertReason"], "low");
            assert_eq!(forecast["underuseHint"], false);
        }
        let early_exhaustion = read(WEEK / 2, 10., &custom);
        assert_eq!(early_exhaustion["projectedRemainingPercent"], 0.);
        assert_eq!(early_exhaustion["underuseHint"], false);
        let mut blocked = quota(WEEK / 2, 100., WEEK);
        blocked["windows"][0]["blocked"] = json!(true);
        assert_eq!(estimate(&blocked, &[], WEEK / 2)[0]["underuseHint"], false);
        let recent: Vec<_> = (0..=12)
            .map(|n| quota(WEEK / 2 - 7200 + n * 600, 96. - 0.5 * n as f64, WEEK))
            .collect();
        let surge = &estimate(recent.last().unwrap(), &recent, WEEK / 2)[0];
        assert_eq!(surge["alert"], "surge");
        assert_eq!(surge["projectedRemainingPercent"], 80.);
        assert_eq!(surge["underuseHint"], false);
    }

    #[test]
    fn credit_targets_use_only_a_reported_future_deadline_and_the_balance_unit() {
        let at = 86_400;
        let s = json!({"observedAt":at,"credits":[{"id":"one","balance":"24","periodEnd":"1970-01-04T00:00:00Z"},
            {"id":"two","balance":"10","resetsAt":2*at},{"id":"unknown","balance":"15"},
            {"id":"expired","balance":"10","resetsAt":at},{"balance":"100","unlimited":true}]});
        let rows = estimate(&s, &[], at);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["targetPerDay"], 12.);
        assert_eq!(rows[0]["targetPerHour"], 0.5);
        assert!(rows[0]["projectedRemainingPercent"].is_null());
        assert_eq!(rows[1]["targetPerDay"], 10.);
        assert!(rows[2]["targetPerDay"].is_null() && rows[3]["targetPerHour"].is_null());
        assert!(estimate(&s, &[], at + 361)[0]["targetPerDay"].is_null());
        let dollars = estimate(
            &json!({"observedAt":at,"prepaidCents":1250,"periodEnd":2*at}),
            &[],
            at,
        );
        assert_eq!(dollars[0]["unit"], "USD");
        // The usage period end is not a deadline for prepaid credit.
        assert!(dollars[0]["targetPerDay"].is_null());
    }

    #[test]
    fn each_new_window_builds_its_rate_from_its_own_readings() {
        let start = 20_000;
        for spacing in [300, 450, 600, 900] {
            // Consumption keeps rising across the reset, so only the reset time separates the runs.
            let mut history = vec![quota(start - spacing, 99., start)];
            for step in 0..5 {
                let at = start + step * spacing;
                let left = 90. - 2. * step as f64;
                let snapshot = quota(at, left, start + WEEK);
                history.push(snapshot.clone());
                let forecast = &estimate(&snapshot, &history, at)[0];
                assert_eq!(
                    forecast["sampleCount"],
                    step + 1,
                    "spacing={spacing}, step={step}"
                );
                if step < 2 || at - start < 900 {
                    assert!(forecast["perHour"].is_null());
                    assert!(forecast["exhaustsAt"].is_null());
                } else {
                    assert_eq!(forecast["perHour"], 7200. / spacing as f64);
                    assert_eq!(
                        forecast["exhaustsAt"],
                        at as f64 + left * spacing as f64 / 2.
                    );
                }
            }
        }
    }

    #[test]
    fn stale_future_and_expired_readings_suppress_both_rates_and_alerts() {
        let latest = 10_000;
        for (now, reset, fresh) in [
            (latest - 1, 20_000, false),
            (latest + 360, 20_000, true),
            (latest + 361, 20_000, false),
            (latest, latest + 1, true),
            (latest, latest, false),
        ] {
            let history = [
                quota(latest - 900, 8., reset),
                quota(latest - 450, 6., reset),
                quota(latest, 4., reset),
            ];
            let forecast = &estimate(&history[2], &history, now)[0];
            assert_eq!(
                forecast["perHour"].as_f64(),
                fresh.then_some(16.),
                "now={now}, reset={reset}"
            );
            assert_eq!(forecast["alert"].as_str(), fresh.then_some("critical"));
            assert_eq!(forecast["exhaustsAt"].as_f64(), fresh.then_some(10_900.));
        }
    }

    // A weekly window opened at 0 and resetting at WEEK, read at `at` with `left` percent remaining.
    fn alert_at(at: u64, left: f64, history: &[(u64, f64)]) -> Value {
        let mut observations: Vec<Value> =
            history.iter().map(|&(t, l)| quota(t, l, WEEK)).collect();
        let snapshot = quota(at, left, WEEK);
        observations.push(snapshot.clone());
        estimate(&snapshot, &observations, at).remove(0)
    }

    #[test]
    fn window_average_pace_sets_amber_and_red() {
        let half = WEEK / 2;
        let on_track = alert_at(half, 50., &[]);
        assert_eq!(
            (on_track["alert"].clone(), on_track["windowId"].clone()),
            (Value::Null, json!("weekly"))
        );
        let amber = alert_at(half, 40., &[]);
        assert_eq!(
            (amber["alert"].as_str(), amber["alertReason"].as_str()),
            (Some("warning"), Some("pace"))
        );
        assert_eq!(
            amber["runsOutAt"],
            json!((half as f64 + 40. / (60. / half as f64)).round())
        );
        let red = alert_at(half, 30., &[]);
        assert_eq!(
            (red["alert"].as_str(), red["alertReason"].as_str()),
            (Some("critical"), Some("pace"))
        );
        let exactly_twice = alert_at(half, 100. / 3., &[]);
        assert_eq!(
            exactly_twice["alert"].as_str(),
            Some("warning"),
            "red needs more than twice what is left"
        );
    }

    #[test]
    fn time_left_uses_the_window_average_pace_and_agrees_with_the_alerts() {
        let half = WEEK / 2;
        let amber = alert_at(half, 40., &[]);
        assert_eq!(amber["paceRunsOutAt"], amber["runsOutAt"]);
        assert_eq!(amber["paceLastsToReset"], false);
        let on_track = alert_at(half, 50., &[]);
        assert!(on_track["alert"].is_null() && on_track["paceRunsOutAt"].is_null());
        assert_eq!(on_track["paceLastsToReset"], true);
        let healthy = alert_at(WEEK / 4, 90., &[]);
        assert_eq!(healthy["paceLastsToReset"], true);
        let early = alert_at(WEEK / 20, 50., &[]);
        assert!(early["paceRunsOutAt"].is_null());
        assert_eq!(
            early["paceLastsToReset"], false,
            "no estimate before a tenth of the window"
        );
        let untouched = alert_at(half, 100., &[]);
        assert_eq!(untouched["paceLastsToReset"], true);
        // A surge keeps its own run-out time; time left still follows the window average.
        let surge = alert_at(
            half,
            60.,
            &(0..12)
                .map(|step| (half - 7200 + step * 600, 66. - step as f64 * 0.5))
                .collect::<Vec<_>>(),
        );
        assert_eq!(surge["alert"].as_str(), Some("surge"));
        assert!(surge["paceRunsOutAt"].is_null());
        assert_eq!(surge["paceLastsToReset"], true);
    }

    #[test]
    fn low_remaining_rules_apply_without_pace_and_early_windows_skip_pace() {
        let late = WEEK * 9 / 10;
        assert_eq!(
            alert_at(late, 15., &[])["alertReason"].as_str(),
            Some("low")
        );
        assert_eq!(alert_at(late, 15., &[])["alert"].as_str(), Some("warning"));
        assert_eq!(alert_at(late, 4., &[])["alert"].as_str(), Some("critical"));
        let early = WEEK / 20;
        assert!(
            alert_at(early, 50., &[])["alert"].is_null(),
            "pace waits for a tenth of the window"
        );
        assert_eq!(
            alert_at(WEEK / 10, 50., &[])["alert"].as_str(),
            Some("critical")
        );
    }

    #[test]
    fn a_fast_recent_stretch_on_a_healthy_bar_is_a_surge() {
        let half = WEEK / 2;
        let ramp = |from: f64| -> Vec<(u64, f64)> {
            (0..12)
                .map(|step| {
                    (
                        half - 7200 + step * 600,
                        100. - (from + (40. - from) * step as f64 / 12.),
                    )
                })
                .collect()
        };
        let surge = alert_at(half, 60., &ramp(34.));
        assert_eq!(
            (surge["alert"].as_str(), surge["alertReason"].as_str()),
            (Some("surge"), Some("surge"))
        );
        assert_eq!(surge["recentMinutes"], 120);
        assert!(surge["surgeRatio"].as_f64().unwrap() > 6.);
        assert!(surge["runsOutAt"].as_f64().unwrap() < WEEK as f64);
        assert!(
            alert_at(half, 60., &ramp(38.))["alert"].is_null(),
            "under 3 points is noise"
        );
        assert!(
            alert_at(half, 59., &[(half - 2400, 46.), (half - 1200, 44.)])["alert"].is_null(),
            "40 minutes of readings is too short"
        );
        assert_eq!(
            alert_at(half, 40., &ramp(14.))["alert"].as_str(),
            Some("warning"),
            "amber beats a surge"
        );
    }

    fn credit(at: u64, purchased: f64, used: f64) -> Value {
        json!({"provider":"openrouter","observedAt":at,"totalCreditsUsd":purchased,"totalUsageUsd":used,"balanceUsd":purchased-used})
    }

    #[test]
    fn dollar_exhaustion_stops_at_zero_balance_and_at_the_one_year_horizon() {
        let year = 366. * 86_400.;
        for (balance, eta) in [
            (-1., Some(2800.)),
            (0., Some(2800.)),
            (year / 900., Some(2800. + year)),
            (year / 900. + 1., None),
        ] {
            let purchased = balance + 2.;
            let history = [
                credit(1000, purchased, 0.),
                credit(1900, purchased, 1.),
                credit(2800, purchased, 2.),
            ];
            let forecast = &estimate(&history[2], &history, 2800)[0];
            assert_eq!(forecast["perHour"], 4.);
            assert_eq!(forecast["exhaustsAt"].as_f64(), eta, "balance={balance}");
        }
    }

    #[test]
    fn dollar_rate_restarts_after_topups_corrections_and_zero_use_has_no_eta() {
        let observations = vec![
            credit(1000, 10., 1.),
            credit(1600, 10., 2.),
            credit(2200, 10., 3.),
        ];
        let result = estimate(&observations[2], &observations, 2200);
        assert_eq!(result[0]["perHour"], 6.);
        assert_eq!(result[0]["exhaustsAt"], 6400.);
        for changed in [credit(2300, 20., 3.), credit(2300, 10., 0.5)] {
            assert!(estimate(
                &changed,
                &[
                    observations[0].clone(),
                    observations[2].clone(),
                    changed.clone()
                ],
                2300
            )[0]["perHour"]
                .is_null());
        }
        let idle = vec![
            credit(1000, 10., 1.),
            credit(1600, 10., 1.),
            credit(2200, 10., 1.),
        ];
        let result = estimate(&idle[2], &idle, 2200);
        assert_eq!(result[0]["perHour"], 0.);
        assert!(result[0]["exhaustsAt"].is_null());
    }
}
