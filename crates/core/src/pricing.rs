use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
    }

    pub fn sub(&mut self, other: &Usage) {
        self.input = self.input.saturating_sub(other.input);
        self.output = self.output.saturating_sub(other.output);
        self.cache_read = self.cache_read.saturating_sub(other.cache_read);
        self.cache_write_5m = self.cache_write_5m.saturating_sub(other.cache_write_5m);
        self.cache_write_1h = self.cache_write_1h.saturating_sub(other.cache_write_1h);
    }

    pub fn is_empty(&self) -> bool {
        *self == Usage::default()
    }

    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write_5m + self.cache_write_1h
    }
}

struct Price {
    input: f64,
    output: f64,
    cache_read: f64,
}

const PRICES: &[(&str, Price)] = &[
    (
        "claude-fable-5-2",
        Price {
            input: 8.0,
            output: 40.0,
            cache_read: 0.20,
        },
    ),
    (
        "claude-mythos-5-2",
        Price {
            input: 8.0,
            output: 40.0,
            cache_read: 0.20,
        },
    ),
    (
        "claude-fable-5-1",
        Price {
            input: 10.0,
            output: 50.0,
            cache_read: 0.25,
        },
    ),
    (
        "claude-mythos-5-1",
        Price {
            input: 10.0,
            output: 50.0,
            cache_read: 0.25,
        },
    ),
    (
        "claude-fable-5",
        Price {
            input: 10.0,
            output: 50.0,
            cache_read: 1.0,
        },
    ),
    (
        "claude-mythos-5",
        Price {
            input: 10.0,
            output: 50.0,
            cache_read: 1.0,
        },
    ),
    (
        "claude-opus-5-5",
        Price {
            input: 4.0,
            output: 20.0,
            cache_read: 0.20,
        },
    ),
    (
        "claude-opus-5",
        Price {
            input: 5.0,
            output: 25.0,
            cache_read: 0.50,
        },
    ),
    (
        "claude-opus-4-8",
        Price {
            input: 5.0,
            output: 25.0,
            cache_read: 0.50,
        },
    ),
    (
        "claude-opus-4-7",
        Price {
            input: 5.0,
            output: 25.0,
            cache_read: 0.50,
        },
    ),
    (
        "claude-opus-4-6",
        Price {
            input: 5.0,
            output: 25.0,
            cache_read: 0.50,
        },
    ),
    (
        "claude-sonnet-5-5",
        Price {
            input: 2.0,
            output: 10.0,
            cache_read: 0.10,
        },
    ),
    (
        "claude-sonnet-5",
        Price {
            input: 2.0,
            output: 10.0,
            cache_read: 0.20,
        },
    ),
    (
        "claude-sonnet-4-6",
        Price {
            input: 3.0,
            output: 15.0,
            cache_read: 0.30,
        },
    ),
    (
        "claude-haiku-5-5",
        Price {
            input: 0.10,
            output: 0.50,
            cache_read: 0.01,
        },
    ),
    (
        "claude-haiku-4-5",
        Price {
            input: 1.0,
            output: 5.0,
            cache_read: 0.10,
        },
    ),
];

pub(crate) fn normalize_model(model: &str) -> &str {
    let model = model.split('[').next().unwrap_or(model);
    match model.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => model,
    }
}

/// Estimated cost split by what was paid for. Cache writes of both lifetimes are one part.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostParts {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl CostParts {
    pub fn total(&self) -> f64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &CostParts) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

pub fn cost_parts(model: &str, usage: &Usage) -> Option<CostParts> {
    let model = normalize_model(model);
    let (_, price) = PRICES.iter().find(|(id, _)| *id == model)?;
    let per_token = |tokens: u64, per_million: f64| tokens as f64 * per_million / 1_000_000.0;
    Some(CostParts {
        input: per_token(usage.input, price.input),
        output: per_token(usage.output, price.output),
        cache_read: per_token(usage.cache_read, price.cache_read),
        cache_write: per_token(usage.cache_write_5m, price.input * 1.25) + per_token(usage.cache_write_1h, price.input * 2.0),
    })
}

/// One line of the price list the estimates use, in US dollars per million tokens.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    pub model: &'static str,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
}

fn price_line(model: &'static str, price: &Price) -> PriceRow {
    PriceRow {
        model,
        input: price.input,
        output: price.output,
        cache_read: price.cache_read,
        cache_write_5m: price.input * 1.25,
        cache_write_1h: price.input * 2.0,
    }
}

/// The whole price list, for showing which prices an estimate was made with.
pub fn price_table() -> Vec<PriceRow> {
    PRICES.iter().map(|&(model, ref price)| price_line(model, price)).collect()
}

/// The line of the price list a model's estimate is made with; `None` for a model without a known price.
pub fn price_row(model: &str) -> Option<PriceRow> {
    let model = normalize_model(model);
    PRICES
        .iter()
        .find(|(id, _)| *id == model)
        .map(|&(id, ref price)| price_line(id, price))
}

pub fn cost_usd(model: &str, usage: &Usage) -> Option<f64> {
    cost_parts(model, usage).map(|parts| parts.total())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_price_line_of_a_model() {
        let row = price_row("claude-haiku-4-5-20251001").unwrap();
        assert_eq!(row.model, "claude-haiku-4-5");
        assert_eq!(Some(&row), price_table().iter().find(|line| line.model == "claude-haiku-4-5"));
        assert_eq!(price_row("claude-opus-5-5[1m]").map(|row| row.model), Some("claude-opus-5-5"));
        assert_eq!(price_row("mystery-1"), None);
    }

    #[test]
    fn normalizes_model_ids() {
        assert_eq!(normalize_model("claude-opus-5-5"), "claude-opus-5-5");
        assert_eq!(normalize_model("claude-opus-5-5[1m]"), "claude-opus-5-5");
        assert_eq!(normalize_model("claude-haiku-4-5-20251001"), "claude-haiku-4-5");
        assert_eq!(normalize_model("claude-opus-5"), "claude-opus-5");
    }

    #[test]
    fn prices_every_token_kind() {
        let usage = Usage {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            cache_write_5m: 1_000_000,
            cache_write_1h: 1_000_000,
        };
        let cost = cost_usd("claude-opus-5-5", &usage).unwrap();
        assert!((cost - (4.0 + 20.0 + 0.20 + 5.0 + 8.0)).abs() < 1e-9);
        assert!(
            (cost_usd(
                "claude-opus-5",
                &Usage {
                    input: 1_000_000,
                    ..Usage::default()
                }
            )
            .unwrap()
                - 5.0)
                .abs()
                < 1e-9
        );
    }

    #[test]
    fn splits_the_cost_by_token_kind() {
        let usage = Usage {
            input: 1_000_000,
            output: 2_000_000,
            cache_read: 3_000_000,
            cache_write_5m: 1_000_000,
            cache_write_1h: 1_000_000,
        };
        let parts = cost_parts("claude-opus-5-5", &usage).unwrap();
        assert!((parts.input - 4.0).abs() < 1e-9 && (parts.output - 40.0).abs() < 1e-9);
        assert!((parts.cache_read - 0.60).abs() < 1e-9 && (parts.cache_write - 13.0).abs() < 1e-9);
        assert!((parts.total() - cost_usd("claude-opus-5-5", &usage).unwrap()).abs() < 1e-9);
        let mut sum = CostParts::default();
        sum.add(&parts);
        sum.add(&parts);
        assert!((sum.total() - 2.0 * parts.total()).abs() < 1e-9);
        assert_eq!(cost_parts("gpt-x", &usage), None);
    }

    #[test]
    fn lists_every_price_with_the_cache_write_multipliers() {
        let table = price_table();
        assert_eq!(table.len(), PRICES.len());
        let opus = table.iter().find(|row| row.model == "claude-opus-5-5").unwrap();
        assert_eq!((opus.input, opus.output, opus.cache_read), (4.0, 20.0, 0.20));
        assert_eq!((opus.cache_write_5m, opus.cache_write_1h), (5.0, 8.0));
    }

    #[test]
    fn unknown_models_have_no_price() {
        assert_eq!(cost_usd("<synthetic>", &Usage::default()), None);
        assert_eq!(cost_usd("gpt-x", &Usage::default()), None);
    }

    #[test]
    fn adds_and_subtracts_usage() {
        let mut total = Usage::default();
        let one = Usage {
            input: 2,
            output: 3,
            cache_read: 4,
            cache_write_5m: 5,
            cache_write_1h: 6,
        };
        total.add(&one);
        total.add(&one);
        total.sub(&one);
        assert_eq!(total, one);
        total.sub(&one);
        total.sub(&one);
        assert!(total.is_empty());
    }
}
