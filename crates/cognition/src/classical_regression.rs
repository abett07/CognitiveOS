//! ASDA8 — Expanded Pure-Rust Classical ML Beyond Classification
//! (OLS Regression, Z-Score Anomaly Detection, Bayesian Failure Prediction).
//!
//! Zero external crates, zero LLM tokens, zero network calls, microsecond execution.
//! All models fail closed on under-sampled or malformed inputs and emit deterministic
//! SHA-256 model digests where applicable.

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

const MIN_REGRESSION_SAMPLES: usize = 5;
const MIN_ANOMALY_SAMPLES: usize = 5;
const MIN_BAYESIAN_EVIDENCE: usize = 5;
const RIDGE_LAMBDA: f64 = 1e-6;
const OOD_MAX_MULTIPLIER: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DurationSample {
    pub input_kib: f64,
    pub step_count: f64,
    pub tool_calls: f64,
    pub observed_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DurationPrediction {
    pub predicted_ms: Option<f64>,
    pub abstained: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegressionEvalMetrics {
    pub sample_count: usize,
    pub mae_ms: f64,
    pub rmse_ms: f64,
    pub abstained_count: usize,
}

/// Ordinary Least Squares (with 1e-6 ridge stabilization) duration regressor
/// over features `[1.0, input_kib, step_count, tool_calls]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearDurationRegressor {
    pub model_name: String,
    pub training_sample_count: usize,
    pub weights: [f64; 4],
    pub max_input_kib: f64,
    pub max_steps: f64,
    pub max_tools: f64,
    pub model_digest_sha256: String,
}

impl LinearDurationRegressor {
    /// Trains an OLS linear regressor on verified task-duration samples.
    /// Fails closed when `samples.len() < 5` or any sample contains non-finite/negative values.
    pub fn train(model_name: &str, samples: &[DurationSample]) -> Result<Self, ContractError> {
        if model_name.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "regression model_name must not be empty".into(),
            ));
        }
        if samples.len() < MIN_REGRESSION_SAMPLES {
            return Err(ContractError::InvalidState(format!(
                "insufficient regression training samples (n={} < {})",
                samples.len(),
                MIN_REGRESSION_SAMPLES
            )));
        }

        let mut xtx = [[0.0_f64; 4]; 4];
        let mut xty = [0.0_f64; 4];
        let mut max_input_kib = 0.0_f64;
        let mut max_steps = 0.0_f64;
        let mut max_tools = 0.0_f64;

        for (idx, s) in samples.iter().enumerate() {
            if !s.input_kib.is_finite()
                || !s.step_count.is_finite()
                || !s.tool_calls.is_finite()
                || !s.observed_ms.is_finite()
                || s.input_kib < 0.0
                || s.step_count < 0.0
                || s.tool_calls < 0.0
                || s.observed_ms < 0.0
            {
                return Err(ContractError::InvalidState(format!(
                    "invalid regression sample at index {idx}: features and observed_ms must be finite and non-negative"
                )));
            }

            if s.input_kib > max_input_kib {
                max_input_kib = s.input_kib;
            }
            if s.step_count > max_steps {
                max_steps = s.step_count;
            }
            if s.tool_calls > max_tools {
                max_tools = s.tool_calls;
            }

            let x = [1.0, s.input_kib, s.step_count, s.tool_calls];
            for r in 0..4 {
                xty[r] += x[r] * s.observed_ms;
                for c in 0..4 {
                    xtx[r][c] += x[r] * x[c];
                }
            }
        }

        // Ridge stabilization: (X^T X + 1e-6 I) w = X^T y.
        for (i, row) in xtx.iter_mut().enumerate() {
            row[i] += RIDGE_LAMBDA;
        }

        let weights = solve_4x4(xtx, xty)?;

        let mut model = Self {
            model_name: model_name.to_string(),
            training_sample_count: samples.len(),
            weights,
            max_input_kib,
            max_steps,
            max_tools,
            model_digest_sha256: String::new(),
        };
        let canonical = serde_json::to_string(&model)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        model.model_digest_sha256 = sha256_hex(canonical.as_bytes());
        Ok(model)
    }

    /// Predicts task duration in milliseconds, abstaining on negative, non-finite,
    /// or out-of-distribution (`> 3.0 * training_max`) inputs.
    pub fn predict(&self, input_kib: f64, step_count: f64, tool_calls: f64) -> DurationPrediction {
        let checks = [
            ("input_kib", input_kib, self.max_input_kib),
            ("step_count", step_count, self.max_steps),
            ("tool_calls", tool_calls, self.max_tools),
        ];

        for (name, val, train_max) in checks {
            if !val.is_finite() {
                return DurationPrediction {
                    predicted_ms: None,
                    abstained: true,
                    reason: Some(format!("non_finite_feature:{name}")),
                };
            }
            if val < 0.0 {
                return DurationPrediction {
                    predicted_ms: None,
                    abstained: true,
                    reason: Some(format!("negative_feature:{name}")),
                };
            }
            if val > OOD_MAX_MULTIPLIER * train_max {
                return DurationPrediction {
                    predicted_ms: None,
                    abstained: true,
                    reason: Some(format!(
                        "ood_feature:{name}:{val:.3}>{:.3}",
                        OOD_MAX_MULTIPLIER * train_max
                    )),
                };
            }
        }

        let raw = self.weights[0]
            + self.weights[1] * input_kib
            + self.weights[2] * step_count
            + self.weights[3] * tool_calls;

        if !raw.is_finite() {
            return DurationPrediction {
                predicted_ms: None,
                abstained: true,
                reason: Some("non_finite_prediction".into()),
            };
        }

        DurationPrediction {
            predicted_ms: Some(raw.max(0.0)),
            abstained: false,
            reason: None,
        }
    }

    /// Evaluates MAE and RMSE across non-abstained predictions on a held-out sample set.
    pub fn evaluate(&self, held_out: &[DurationSample]) -> RegressionEvalMetrics {
        let mut abstained_count = 0usize;
        let mut evaluated_count = 0usize;
        let mut abs_err_sum = 0.0_f64;
        let mut sq_err_sum = 0.0_f64;

        for s in held_out {
            let pred = self.predict(s.input_kib, s.step_count, s.tool_calls);
            match pred.predicted_ms {
                Some(p) if !pred.abstained => {
                    let err = p - s.observed_ms;
                    abs_err_sum += err.abs();
                    sq_err_sum += err * err;
                    evaluated_count += 1;
                }
                _ => {
                    abstained_count += 1;
                }
            }
        }

        let (mae_ms, rmse_ms) = if evaluated_count == 0 {
            (0.0, 0.0)
        } else {
            let denom = evaluated_count as f64;
            (abs_err_sum / denom, (sq_err_sum / denom).sqrt())
        };

        RegressionEvalMetrics {
            sample_count: held_out.len(),
            mae_ms,
            rmse_ms,
            abstained_count,
        }
    }
}

/// Deterministic Gaussian elimination with partial pivoting for 4x4 linear systems.
fn solve_4x4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Result<[f64; 4], ContractError> {
    for col in 0..4 {
        let mut pivot_row = col;
        let mut pivot_abs = a[col][col].abs();
        for (row, a_row) in a.iter().enumerate().skip(col + 1) {
            let candidate = a_row[col].abs();
            if candidate > pivot_abs {
                pivot_abs = candidate;
                pivot_row = row;
            }
        }
        if !pivot_abs.is_finite() || pivot_abs < 1e-12 {
            return Err(ContractError::InvalidState(
                "singular or ill-conditioned regression normal matrix".into(),
            ));
        }
        if pivot_row != col {
            a.swap(col, pivot_row);
            b.swap(col, pivot_row);
        }

        let pivot = a[col][col];
        for row in (col + 1)..4 {
            let factor = a[row][col] / pivot;
            a[row][col] = 0.0;
            for k in (col + 1)..4 {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }

    let mut w = [0.0_f64; 4];
    for row in (0..4).rev() {
        let mut sum = b[row];
        for k in (row + 1)..4 {
            sum -= a[row][k] * w[k];
        }
        let val = sum / a[row][row];
        if !val.is_finite() {
            return Err(ContractError::InvalidState(
                "non-finite regression weight produced".into(),
            ));
        }
        w[row] = val;
    }
    Ok(w)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnomalyAssessment {
    pub value: f64,
    pub z_score: f64,
    pub is_anomaly: bool,
    pub reason: Option<String>,
}

/// Pure-Rust Z-score anomaly detector for latency, memory, and token spike detection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZScoreAnomalyDetector {
    pub metric_name: String,
    pub baseline_count: usize,
    pub mean: f64,
    pub std_dev: f64,
    pub z_threshold: f64,
    pub model_digest_sha256: String,
}

impl ZScoreAnomalyDetector {
    /// Fits a Z-score detector on baseline observations.
    /// Fails closed when `baseline_values.len() < 5`, any value is non-finite, or `z_threshold <= 0.0`.
    pub fn fit(
        metric_name: &str,
        baseline_values: &[f64],
        z_threshold: f64,
    ) -> Result<Self, ContractError> {
        if metric_name.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "anomaly detector metric_name must not be empty".into(),
            ));
        }
        if baseline_values.len() < MIN_ANOMALY_SAMPLES {
            return Err(ContractError::InvalidState(format!(
                "insufficient anomaly baseline samples (n={} < {})",
                baseline_values.len(),
                MIN_ANOMALY_SAMPLES
            )));
        }
        if !z_threshold.is_finite() || z_threshold <= 0.0 {
            return Err(ContractError::InvalidState(
                "z_threshold must be finite and strictly positive".into(),
            ));
        }
        if baseline_values.iter().any(|v| !v.is_finite()) {
            return Err(ContractError::InvalidState(
                "anomaly baseline values must all be finite".into(),
            ));
        }

        let n = baseline_values.len() as f64;
        let mean = baseline_values.iter().sum::<f64>() / n;
        let variance = baseline_values
            .iter()
            .map(|v| {
                let d = *v - mean;
                d * d
            })
            .sum::<f64>()
            / (n - 1.0);
        let std_dev = variance.max(0.0).sqrt();

        let mut detector = Self {
            metric_name: metric_name.to_string(),
            baseline_count: baseline_values.len(),
            mean,
            std_dev,
            z_threshold,
            model_digest_sha256: String::new(),
        };
        let canonical = serde_json::to_string(&detector)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        detector.model_digest_sha256 = sha256_hex(canonical.as_bytes());
        Ok(detector)
    }

    /// Scores a new observation against the fitted baseline distribution.
    pub fn score(&self, value: f64) -> AnomalyAssessment {
        if !value.is_finite() {
            return AnomalyAssessment {
                value,
                z_score: f64::INFINITY,
                is_anomaly: true,
                reason: Some("non_finite_observation".into()),
            };
        }

        let diff = value - self.mean;
        if self.std_dev <= 1e-12 {
            if diff.abs() <= 1e-12 {
                return AnomalyAssessment {
                    value,
                    z_score: 0.0,
                    is_anomaly: false,
                    reason: None,
                };
            }
            let z_score = if diff > 0.0 {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            return AnomalyAssessment {
                value,
                z_score,
                is_anomaly: true,
                reason: Some("zero_variance_baseline_deviation".into()),
            };
        }

        let z_score = diff / self.std_dev;
        let is_anomaly = z_score.abs() > self.z_threshold;
        let reason = if is_anomaly {
            Some(format!(
                "z_score_exceeds_threshold:{:.3}>{:.3}",
                z_score.abs(),
                self.z_threshold
            ))
        } else {
            None
        };

        AnomalyAssessment {
            value,
            z_score,
            is_anomaly,
            reason,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailureRiskEstimate {
    pub task_class: String,
    pub observations: usize,
    pub posterior_mean: f64,
    pub half_width_95: f64,
    pub sufficient_evidence: bool,
}

/// Beta-Binomial conjugate updater for calibrated task-class failure probability estimation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BayesianFailurePredictor {
    pub task_class: String,
    pub alpha: f64,
    pub beta: f64,
    pub observations: usize,
}

impl BayesianFailurePredictor {
    /// Creates a new Beta-Binomial failure predictor with positive prior parameters.
    /// Non-finite or non-positive prior parameters fall back to a uniform `Beta(1.0, 1.0)` prior.
    pub fn new(task_class: &str, prior_alpha: f64, prior_beta: f64) -> Self {
        let alpha = if prior_alpha.is_finite() && prior_alpha > 0.0 {
            prior_alpha
        } else {
            1.0
        };
        let beta = if prior_beta.is_finite() && prior_beta > 0.0 {
            prior_beta
        } else {
            1.0
        };
        Self {
            task_class: task_class.to_string(),
            alpha,
            beta,
            observations: 0,
        }
    }

    /// Updates the conjugate Beta posterior with a single binary task outcome.
    pub fn observe(&mut self, failed: bool) {
        if failed {
            self.alpha += 1.0;
        } else {
            self.beta += 1.0;
        }
        self.observations += 1;
    }

    /// Returns the calibrated posterior failure mean and 95% credible half-width.
    /// Sets `sufficient_evidence = false` whenever `observations < 5` so callers never
    /// claim high certainty on under-sampled task classes.
    pub fn predict_failure_risk(&self) -> FailureRiskEstimate {
        let total = self.alpha + self.beta;
        let posterior_mean = self.alpha / total;
        let variance = (self.alpha * self.beta) / (total * total * (total + 1.0));
        let half_width_95 = (1.96 * variance.max(0.0).sqrt()).clamp(0.0, 1.0);
        let sufficient_evidence = self.observations >= MIN_BAYESIAN_EVIDENCE;

        FailureRiskEstimate {
            task_class: self.task_class.clone(),
            observations: self.observations,
            posterior_mean,
            half_width_95,
            sufficient_evidence,
        }
    }
}
