//! Greedy CTC decoding, ported from `transcribe-rs` `decode/ctc.rs`
//! (MIT licensed).

/// One emitted token and the encoder frames `[first_frame, end_frame)` it spans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtcEmission {
    pub id: i64,
    pub first_frame: usize,
    pub end_frame: usize,
}

/// For each time step, selects the token with highest logit. Skips blank
/// tokens and consecutive repeated tokens.
pub fn ctc_greedy_decode(
    logits: &ndarray::ArrayView3<f32>,
    num_frames: usize,
    blank_id: i64,
) -> Vec<CtcEmission> {
    let vocab_size = logits.shape()[2];
    let mut tokens: Vec<CtcEmission> = Vec::new();
    let mut prev_id: i64 = -1;

    for t in 0..num_frames {
        let mut max_val = f32::NEG_INFINITY;
        let mut max_id: i64 = 0;
        for v in 0..vocab_size {
            let val = logits[[0, t, v]];
            if val > max_val {
                max_val = val;
                max_id = v as i64;
            }
        }

        if max_id != blank_id {
            if max_id != prev_id {
                tokens.push(CtcEmission {
                    id: max_id,
                    first_frame: t,
                    end_frame: t + 1,
                });
            } else if let Some(last) = tokens.last_mut() {
                last.end_frame = t + 1;
            }
        }
        prev_id = max_id;
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_keeps_emission_ranges_and_blank_separates_repeated_ids() {
        let ids = [0, 1, 1, 0, 1, 2, 2, 0];
        let logits =
            ndarray::Array3::from_shape_fn(
                (1, ids.len(), 3),
                |(_, t, v)| {
                    if ids[t] == v {
                        1.0
                    } else {
                        0.0
                    }
                },
            );
        let tokens = ctc_greedy_decode(&logits.view(), ids.len(), 0);
        assert_eq!(
            tokens
                .into_iter()
                .map(|t| (t.id, t.first_frame, t.end_frame))
                .collect::<Vec<_>>(),
            [(1, 1, 3), (1, 4, 5), (2, 5, 7)]
        );
    }
}
