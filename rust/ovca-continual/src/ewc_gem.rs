//! Analytical Diagonal Fisher EWC + Closed-Form GEM Half-Space Projection + 10-Bin Binary ECE.
//!
//! Pure synchronous Rust with zero external math or ML runtime dependencies.

use serde::{Deserialize, Serialize};

/// Compact pure-Rust 2-layer LeakyReLU MLP calibrator head with post-hoc temperature scaling.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactCalibratorHead {
    pub name: String,
    pub input_dim: usize,
    pub hidden_dim: usize,
    pub w1: Vec<f64>,
    pub b1: Vec<f64>,
    pub w2: Vec<f64>,
    pub b2: f64,
    pub temperature: f64,
}

impl CompactCalibratorHead {
    /// Deterministic PRNG initialization for reproducible reference experiments.
    pub fn deterministic_init(
        name: impl Into<String>,
        input_dim: usize,
        hidden_dim: usize,
        seed: u64,
    ) -> Self {
        let mut state = seed.wrapping_add(0xD1B5_4A32_D192_ED03);
        let mut next_w = |scale: f64| -> f64 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let unit = ((state >> 32) as f64) / (u32::MAX as f64);
            (unit * 2.0 - 1.0) * scale
        };
        let scale1 = (2.0 / input_dim.max(1) as f64).sqrt();
        let scale2 = (1.0 / hidden_dim.max(1) as f64).sqrt();
        let w1 = (0..hidden_dim * input_dim)
            .map(|_| next_w(scale1))
            .collect();
        let b1 = vec![0.0; hidden_dim];
        let w2 = (0..hidden_dim).map(|_| next_w(scale2)).collect();
        Self {
            name: name.into(),
            input_dim,
            hidden_dim,
            w1,
            b1,
            w2,
            b2: 0.0,
            temperature: 1.0,
        }
    }

    fn forward_internal(&self, x: &[f64]) -> (Vec<f64>, f64, f64) {
        let mut hidden = vec![0.0; self.hidden_dim];
        for (h, hidden_val) in hidden.iter_mut().enumerate().take(self.hidden_dim) {
            let offset = h * self.input_dim;
            let mut z = self.b1[h];
            for i in 0..self.input_dim {
                let xv = x.get(i).copied().unwrap_or(0.0);
                z += self.w1[offset + i] * xv;
            }
            *hidden_val = if z > 0.0 { z } else { 0.05 * z };
        }
        let mut logit = self.b2;
        for (h, &hidden_val) in hidden.iter().enumerate().take(self.hidden_dim) {
            logit += self.w2[h] * hidden_val;
        }
        let temp = self.temperature.max(0.1);
        let prob = sigmoid(logit / temp);
        (hidden, logit, prob)
    }

    pub fn predict_proba(&self, x: &[f64]) -> f64 {
        self.forward_internal(x).2
    }

    /// Total trainable scalar parameters across `[w1, b1, w2, b2]`.
    pub fn param_count(&self) -> usize {
        self.w1.len() + self.b1.len() + self.w2.len() + 1
    }

    /// Flattens trainable parameters in canonical `[w1, b1, w2, b2]` order.
    pub fn flatten_params(&self) -> Vec<f64> {
        let mut flat = Vec::with_capacity(self.param_count());
        flat.extend_from_slice(&self.w1);
        flat.extend_from_slice(&self.b1);
        flat.extend_from_slice(&self.w2);
        flat.push(self.b2);
        flat
    }

    /// Restores trainable parameters from canonical `[w1, b1, w2, b2]` slice.
    pub fn set_flattened_params(&mut self, params: &[f64]) {
        if params.len() != self.param_count() {
            return;
        }
        let n_w1 = self.w1.len();
        let n_b1 = self.b1.len();
        let n_w2 = self.w2.len();
        self.w1.copy_from_slice(&params[0..n_w1]);
        self.b1.copy_from_slice(&params[n_w1..n_w1 + n_b1]);
        self.w2
            .copy_from_slice(&params[n_w1 + n_b1..n_w1 + n_b1 + n_w2]);
        self.b2 = params[n_w1 + n_b1 + n_w2];
    }

    fn grad_scaled_logit(&self, x: &[f64]) -> (f64, Vec<f64>) {
        let (hidden, _logit, prob) = self.forward_internal(x);
        let inv_temp = 1.0 / self.temperature.max(0.1);

        let n_w1 = self.w1.len();
        let n_b1 = self.b1.len();
        let n_w2 = self.w2.len();
        let mut ds = vec![0.0; n_w1 + n_b1 + n_w2 + 1];

        for (h, &hid) in hidden.iter().enumerate().take(self.hidden_dim) {
            let act_deriv = if hid > 0.0 { 1.0 } else { 0.05 };
            let dz_scaled = self.w2[h] * act_deriv * inv_temp;
            let offset = h * self.input_dim;
            for i in 0..self.input_dim {
                let xv = x.get(i).copied().unwrap_or(0.0);
                ds[offset + i] = dz_scaled * xv;
            }
            ds[n_w1 + h] = dz_scaled;
            ds[n_w1 + n_b1 + h] = hid * inv_temp;
        }
        ds[n_w1 + n_b1 + n_w2] = inv_temp;
        (prob, ds)
    }

    /// Exact analytical Binary Cross-Entropy loss and gradient vector over `[w1, b1, w2, b2]`.
    pub fn grad_bce(&self, x: &[f64], target: f64) -> (f64, Vec<f64>) {
        let (prob, mut grad) = self.grad_scaled_logit(x);
        let y = target.clamp(0.0, 1.0);
        let eps = 1e-9;
        let loss = -(y * (prob + eps).ln() + (1.0 - y) * (1.0 - prob + eps).ln());
        let diff = prob - y;
        for g in &mut grad {
            *g *= diff;
        }
        (loss, grad)
    }

    /// Exact analytical Bernoulli Diagonal Fisher Information Matrix:
    /// `F_i = (1 / N) * sum_x p(x)(1 - p(x)) * (d(logit(x) / T) / d theta_i)^2`.
    pub fn compute_diagonal_fisher(&self, inputs: &[Vec<f64>]) -> Vec<f64> {
        let n_params = self.param_count();
        let mut fisher = vec![0.0; n_params];
        if inputs.is_empty() {
            return fisher;
        }
        for x in inputs {
            let (prob, ds) = self.grad_scaled_logit(x);
            let var = prob * (1.0 - prob);
            for (f, &dsi) in fisher.iter_mut().zip(ds.iter()) {
                *f += var * dsi * dsi;
            }
        }
        let inv_n = 1.0 / (inputs.len() as f64);
        for f in &mut fisher {
            *f *= inv_n;
        }
        fisher
    }

    /// Quadratic Fisher divergence `Delta_theta^T F_K Delta_theta` from `anchor_params`.
    pub fn fisher_divergence(&self, anchor_params: &[f64], fisher_diag: &[f64]) -> f64 {
        let theta = self.flatten_params();
        if anchor_params.len() != theta.len() || fisher_diag.len() != theta.len() {
            return 0.0;
        }
        theta
            .iter()
            .zip(anchor_params.iter())
            .zip(fisher_diag.iter())
            .map(|((&t, &a), &f)| f.max(0.0) * (t - a).powi(2))
            .sum()
    }

    /// Continual learning optimizer combining:
    /// 1. Analytical Diagonal Fisher EWC quadratic spring,
    /// 2. GEM past-anchor replay + closed-form half-space gradient projection (`<g, g_ref> >= 0`),
    /// 3. Exact Fisher ellipsoid trust-region clamp (`Delta_theta^T F_K Delta_theta <= eps^2`).
    #[allow(clippy::too_many_arguments)]
    pub fn train_continual_ewc_gem(
        &mut self,
        new_dataset: &[(Vec<f64>, f64)],
        gem_anchors: &[(Vec<f64>, f64)],
        anchor_params: &[f64],
        fisher_diag: &[f64],
        epochs: usize,
        lr: f64,
        lambda_ewc: f64,
        lambda_replay: f64,
        max_fisher_radius_sq: f64,
    ) {
        if new_dataset.is_empty() || epochs == 0 {
            return;
        }
        let n_params = self.param_count();
        let has_ewc_state = anchor_params.len() == n_params && fisher_diag.len() == n_params;
        let n_w1 = self.w1.len();
        let n_b1 = self.b1.len();
        let n_w2 = self.w2.len();
        let inv_new = 1.0 / (new_dataset.len() as f64);
        let l2_stab = 1e-5;

        for _ in 0..epochs {
            let theta = self.flatten_params();
            let mut g = vec![0.0; n_params];
            for (x, y) in new_dataset {
                let (_loss, sample_g) = self.grad_bce(x, *y);
                for (gi, &sgi) in g.iter_mut().zip(sample_g.iter()) {
                    *gi += sgi;
                }
            }
            for gi in &mut g {
                *gi *= inv_new;
            }

            for i in 0..n_w1 {
                g[i] += l2_stab * theta[i];
            }
            for i in (n_w1 + n_b1)..(n_w1 + n_b1 + n_w2) {
                g[i] += l2_stab * theta[i];
            }

            if has_ewc_state && lambda_ewc > 0.0 {
                for i in 0..n_params {
                    g[i] += lambda_ewc * fisher_diag[i].max(0.0) * (theta[i] - anchor_params[i]);
                }
            }

            if !gem_anchors.is_empty() {
                let inv_ref = 1.0 / (gem_anchors.len() as f64);
                let mut g_ref = vec![0.0; n_params];
                for (x, y) in gem_anchors {
                    let (_loss, sample_g) = self.grad_bce(x, *y);
                    for (gri, &sgi) in g_ref.iter_mut().zip(sample_g.iter()) {
                        *gri += sgi;
                    }
                }
                for gri in &mut g_ref {
                    *gri *= inv_ref;
                }

                if lambda_replay > 0.0 {
                    for i in 0..n_params {
                        g[i] += lambda_replay * g_ref[i];
                    }
                }

                let dot: f64 = g.iter().zip(g_ref.iter()).map(|(&gi, &ri)| gi * ri).sum();
                if dot < 0.0 {
                    let ref_norm_sq: f64 = g_ref.iter().map(|&ri| ri * ri).sum();
                    let coeff = dot / (ref_norm_sq + 1e-12);
                    for i in 0..n_params {
                        g[i] -= coeff * g_ref[i];
                    }
                }
            }

            let mut next_theta = theta;
            for i in 0..n_params {
                next_theta[i] -= lr * g[i];
            }

            if has_ewc_state && max_fisher_radius_sq > 0.0 {
                let d_sq: f64 = (0..n_params)
                    .map(|i| fisher_diag[i].max(0.0) * (next_theta[i] - anchor_params[i]).powi(2))
                    .sum();
                if d_sq > max_fisher_radius_sq {
                    let scale = (max_fisher_radius_sq / d_sq).sqrt() * (1.0 - 1e-12);
                    for i in 0..n_params {
                        next_theta[i] =
                            anchor_params[i] + scale * (next_theta[i] - anchor_params[i]);
                    }
                }
            }

            self.set_flattened_params(&next_theta);
        }
    }

    /// Mean squared probability error `mean((p - y)^2)` in `[0.0, 1.0]`.
    pub fn brier_score(&self, dataset: &[(Vec<f64>, f64)]) -> f64 {
        if dataset.is_empty() {
            return 0.0;
        }
        let sum: f64 = dataset
            .iter()
            .map(|(x, y)| (self.predict_proba(x) - y.clamp(0.0, 1.0)).powi(2))
            .sum();
        sum / (dataset.len() as f64)
    }

    /// 10-bin Binary Expected Calibration Error (ECE) in `[0.0, 1.0]`.
    pub fn binary_ece_10_bin(&self, dataset: &[(Vec<f64>, f64)]) -> f64 {
        if dataset.is_empty() {
            return 0.0;
        }
        let mut counts = [0usize; 10];
        let mut prob_sums = [0.0_f64; 10];
        let mut target_sums = [0.0_f64; 10];
        for (x, y) in dataset {
            let p = self.predict_proba(x).clamp(0.0, 1.0);
            let yt = y.clamp(0.0, 1.0);
            let bin = ((p * 10.0).floor() as usize).min(9);
            counts[bin] += 1;
            prob_sums[bin] += p;
            target_sums[bin] += yt;
        }
        let n = dataset.len() as f64;
        let mut ece = 0.0;
        for m in 0..10 {
            if counts[m] > 0 {
                let c = counts[m] as f64;
                let avg_p = prob_sums[m] / c;
                let avg_y = target_sums[m] / c;
                ece += (c / n) * (avg_p - avg_y).abs();
            }
        }
        ece
    }
}

pub fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
}
