//! Sub-millisecond pure-Rust time-series forecasting & anomaly detection.
//!
//! Combines three complementary statistical detectors (replacing heavy Python
//! Prophet/Statsmodels/Pandas workers for real-time operational DBA telemetry):
//! 1. Holt's Double Exponential Smoothing (level + trend horizon breach forecasting)
//! 2. Median Absolute Deviation (MAD) robust modified Z-score outlier detection
//! 3. One-sided upper CUSUM online changepoint detection for gradual regime shifts

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnomalyKind {
    CpuSpike,
    OomRisk,
    TablespaceFull,
    StorageExhaustion,
    SessionOverflow,
    IoBottleneck,
    ReplicationLag,
    LockContention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrendDirection {
    Rising,
    Falling,
    Stable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForecastRequest {
    pub target_name: String,
    pub metric_name: String,
    pub anomaly_kind: AnomalyKind,
    /// Ordered metric observations sampled every `step_minutes`.
    pub values: Vec<f64>,
    pub step_minutes: u32,
    pub horizon_steps: usize,
    pub threshold: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastResult {
    pub target_name: String,
    pub metric_name: String,
    pub anomaly_kind: AnomalyKind,
    pub current_value: f64,
    pub predicted_peak: f64,
    pub threshold: f64,
    pub breach_predicted: bool,
    pub breach_horizon_minutes: Option<u32>,
    pub probability: f64,
    pub trend_direction: TrendDirection,
    pub mad_outlier_indices: Vec<usize>,
    pub cusum_changepoint_detected: bool,
    pub forecast_points: Vec<f64>,
}

/// Runs Holt linear-trend forecasting, MAD outlier detection, and CUSUM changepoint analysis.
#[must_use]
pub fn forecast_series(req: &ForecastRequest) -> ForecastResult {
    if req.values.len() < 4 {
        let current = req.values.last().copied().unwrap_or(0.0);
        return ForecastResult {
            target_name: req.target_name.clone(),
            metric_name: req.metric_name.clone(),
            anomaly_kind: req.anomaly_kind,
            current_value: current,
            predicted_peak: current,
            threshold: req.threshold,
            breach_predicted: current >= req.threshold,
            breach_horizon_minutes: if current >= req.threshold {
                Some(0)
            } else {
                None
            },
            probability: if current >= req.threshold { 0.95 } else { 0.0 },
            trend_direction: TrendDirection::Stable,
            mad_outlier_indices: Vec::new(),
            cusum_changepoint_detected: false,
            forecast_points: Vec::new(),
        };
    }

    let step_mins = req.step_minutes.max(1);
    let horizon_steps = req.horizon_steps.clamp(1, 288);

    // 1. Holt's Double Exponential Smoothing (alpha = 0.45, beta = 0.25)
    let alpha = 0.45_f64;
    let beta = 0.25_f64;
    let mut level = req.values[0];
    let mut trend = req.values[1] - req.values[0];

    for &y in req.values.iter().skip(1) {
        let prev_level = level;
        level = alpha * y + (1.0 - alpha) * (level + trend);
        trend = beta * (level - prev_level) + (1.0 - beta) * trend;
    }

    let mut forecast_points = Vec::with_capacity(horizon_steps);
    let mut predicted_peak = req.values.last().copied().unwrap_or(level);
    let mut breach_step: Option<usize> = None;

    for h in 1..=horizon_steps {
        let yhat = level + (h as f64) * trend;
        forecast_points.push((yhat * 100.0).round() / 100.0);
        if yhat > predicted_peak {
            predicted_peak = yhat;
        }
        if breach_step.is_none() && yhat >= req.threshold {
            breach_step = Some(h);
        }
    }

    let current_value = req.values.last().copied().unwrap_or(0.0);
    if current_value >= req.threshold {
        breach_step = Some(0);
    }

    // 2. Robust MAD Modified Z-score outlier detection
    let mad_outlier_indices = detect_mad_outliers(&req.values, 3.5);

    // 3. One-sided upper CUSUM online changepoint detector
    let cusum_changepoint_detected = detect_upper_cusum_changepoint(&req.values);

    // 4. Trend classification across recent half vs first half
    let trend_direction = classify_trend(&req.values);

    // 5. Probability estimate combining breach margin, trend, and changepoint evidence
    let breach_predicted = breach_step.is_some();
    let probability = if let Some(step) = breach_step {
        let denom = req.threshold.abs().max(1.0);
        let margin = ((predicted_peak - req.threshold) / denom).clamp(0.0, 0.5);
        let immediacy = 1.0 - (step as f64 / (horizon_steps as f64 + 1.0)) * 0.25;
        let cp_boost = if cusum_changepoint_detected {
            0.08
        } else {
            0.0
        };
        ((0.68 + margin * 0.4 + cp_boost) * immediacy).clamp(0.50, 0.99)
    } else {
        let proximity = (predicted_peak / req.threshold.abs().max(1.0)).clamp(0.0, 1.0);
        (proximity * 0.35).clamp(0.0, 0.45)
    };

    ForecastResult {
        target_name: req.target_name.clone(),
        metric_name: req.metric_name.clone(),
        anomaly_kind: req.anomaly_kind,
        current_value,
        predicted_peak: (predicted_peak * 100.0).round() / 100.0,
        threshold: req.threshold,
        breach_predicted,
        breach_horizon_minutes: breach_step.map(|s| (s as u32).saturating_mul(step_mins)),
        probability: (probability * 1000.0).round() / 1000.0,
        trend_direction,
        mad_outlier_indices,
        cusum_changepoint_detected,
        forecast_points,
    }
}

/// Identifies anomalous indices where `|0.6745 * (x - median) / MAD| > z_threshold`.
#[must_use]
pub fn detect_mad_outliers(values: &[f64], z_threshold: f64) -> Vec<usize> {
    if values.len() < 5 {
        return Vec::new();
    }
    let med = median(values);
    let abs_devs: Vec<f64> = values.iter().map(|v| (v - med).abs()).collect();
    let mad = median(&abs_devs);
    if mad <= f64::EPSILON {
        return Vec::new();
    }
    values
        .iter()
        .enumerate()
        .filter_map(|(idx, &v)| {
            let z = (0.6745 * (v - med) / mad).abs();
            if z > z_threshold {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

/// Detects sustained upward regime shifts using one-sided CUSUM over the baseline half.
#[must_use]
pub fn detect_upper_cusum_changepoint(values: &[f64]) -> bool {
    if values.len() < 8 {
        return false;
    }
    let split = values.len() / 2;
    let baseline = &values[..split];
    let mean = baseline.iter().sum::<f64>() / (baseline.len() as f64);
    let sum_sq: f64 = baseline.iter().map(|v| (v - mean).powi(2)).sum();
    let var = sum_sq / (baseline.len() as f64);
    let sigma = var.sqrt().max(0.5);

    let slack = 0.5 * sigma;
    let decision_h = 4.0 * sigma;
    let mut s_pos = 0.0_f64;

    for &v in values.iter().skip(split) {
        s_pos = (s_pos + (v - mean - slack)).max(0.0);
        if s_pos > decision_h {
            return true;
        }
    }
    false
}

fn classify_trend(values: &[f64]) -> TrendDirection {
    let mid = values.len() / 2;
    let first = values[..mid].iter().sum::<f64>() / (mid.max(1) as f64);
    let second = values[mid..].iter().sum::<f64>() / ((values.len() - mid).max(1) as f64);
    let pct = (second - first) / first.abs().max(1.0) * 100.0;
    if pct > 8.0 {
        TrendDirection::Rising
    } else if pct < -8.0 {
        TrendDirection::Falling
    } else {
        TrendDirection::Stable
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holt_forecaster_predicts_tablespace_breach_with_cusum_shift() {
        let req = ForecastRequest {
            target_name: "pg18-lab-primary".to_string(),
            metric_name: "tablespace_used_percent".to_string(),
            anomaly_kind: AnomalyKind::TablespaceFull,
            values: vec![
                62.0, 62.5, 63.0, 63.2, 64.0, 65.5, 68.0, 71.0, 74.5, 78.0, 81.5, 85.0,
            ],
            step_minutes: 5,
            horizon_steps: 12,
            threshold: 90.0,
        };
        let res = forecast_series(&req);
        assert!(res.breach_predicted);
        assert_eq!(res.trend_direction, TrendDirection::Rising);
        assert!(res.cusum_changepoint_detected);
        assert!(res.breach_horizon_minutes.is_some_and(|m| m > 0 && m <= 30));
        assert!(res.probability >= 0.70);
    }

    #[test]
    fn mad_outlier_detector_catches_isolated_spike() {
        let data = vec![20.0, 21.0, 20.5, 19.8, 20.2, 95.0, 20.1, 19.9, 20.3];
        let outliers = detect_mad_outliers(&data, 3.5);
        assert_eq!(outliers, vec![5]);
    }
}
