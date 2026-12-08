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

    /// Whether no part is smaller than in `other`: a running total that only grew since `other`.
    pub fn covers(&self, other: &Usage) -> bool {
        self.input >= other.input
            && self.output >= other.output
            && self.cache_read >= other.cache_read
            && self.cache_write_5m >= other.cache_write_5m
            && self.cache_write_1h >= other.cache_write_1h
    }

    pub fn is_empty(&self) -> bool {
        *self == Usage::default()
    }

    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write_5m + self.cache_write_1h
    }
}

/// Marks usage of a request that crossed its model's long-context threshold: `gpt-6-astra[long]`. Providers add it
/// to the model name when a request was that large, so the tokens are priced at the higher rate.
pub const LONG_TIER: &str = "[long]";

/// Prices of a request above the long-context threshold of its model.
struct Long {
    /// Input tokens (cached ones included) a request must exceed.
    above: u64,
    input: f64,
    output: f64,
    cache_read: f64,
}

struct Price {
    input: f64,
    output: f64,
    cache_read: f64,
    /// Multipliers of `input` for a 5-minute and a 1-hour cache write; `None` for vendors that do not bill writes.
    cache_write: Option<(f64, f64)>,
    long: Option<Long>,
}

impl Price {
    /// Anthropic: cache writes cost 1.25x (5 minutes) and 2x (1 hour) of the input price.
    const fn anthropic(input: f64, output: f64, cache_read: f64) -> Price {
        Price {
            input,
            output,
            cache_read,
            cache_write: Some((1.25, 2.0)),
            long: None,
        }
    }

    /// OpenAI: no charge for cache writes. A request with more than 272K input tokens pays 2x for input (cached
    /// input included) and 1.5x for output.
    const fn openai(input: f64, cache_read: f64, output: f64) -> Price {
        Price {
            input,
            output,
            cache_read,
            cache_write: None,
            long: Some(Long {
                above: OPENAI_LONG,
                input: input * 2.0,
                output: output * 1.5,
                cache_read: cache_read * 2.0,
            }),
        }
    }

    /// Gemini: no charge for cache writes here (context caching is billed by storage time, which no session file
    /// records).
    const fn gemini(input: f64, cache_read: f64, output: f64, long: Option<Long>) -> Price {
        Price {
            input,
            output,
            cache_read,
            cache_write: None,
            long,
        }
    }
}

/// Input tokens of one request above which OpenAI and Gemini charge their long-context prices.
pub const OPENAI_LONG: u64 = 272_000;
pub const GEMINI_LONG: u64 = 200_000;

/// US dollars per million tokens, from the vendors' price pages (2026-12-05).
const PRICES: &[(&str, Price)] = &[
    ("claude-fable-5-2", Price::anthropic(8.0, 40.0, 0.20)),
    ("claude-mythos-5-2", Price::anthropic(8.0, 40.0, 0.20)),
    ("claude-fable-5-1", Price::anthropic(10.0, 50.0, 0.25)),
    ("claude-mythos-5-1", Price::anthropic(10.0, 50.0, 0.25)),
    ("claude-fable-5", Price::anthropic(10.0, 50.0, 1.0)),
    ("claude-mythos-5", Price::anthropic(10.0, 50.0, 1.0)),
    ("claude-opus-5-5", Price::anthropic(4.0, 20.0, 0.20)),
    ("claude-opus-5", Price::anthropic(5.0, 25.0, 0.50)),
    ("claude-opus-4-8", Price::anthropic(5.0, 25.0, 0.50)),
    ("claude-opus-4-7", Price::anthropic(5.0, 25.0, 0.50)),
    ("claude-opus-4-6", Price::anthropic(5.0, 25.0, 0.50)),
    ("claude-sonnet-5-5", Price::anthropic(2.0, 10.0, 0.10)),
    ("claude-sonnet-5", Price::anthropic(2.0, 10.0, 0.20)),
    ("claude-sonnet-4-6", Price::anthropic(3.0, 15.0, 0.30)),
    ("claude-haiku-5-5", Price::anthropic(0.10, 0.50, 0.01)),
    ("claude-haiku-4-5", Price::anthropic(1.0, 5.0, 0.10)),
    ("gpt-6-astra", Price::openai(10.0, 1.0, 50.0)),
    ("gpt-6.1-sol", Price::openai(2.0, 0.10, 10.0)),
    ("gpt-5.6-sol", Price::openai(5.0, 0.50, 30.0)),
    ("gpt-6-luna", Price::openai(0.10, 0.01, 0.50)),
    (
        "gemini-3.1-pro-preview",
        Price::gemini(
            2.0,
            0.20,
            12.0,
            Some(Long {
                above: GEMINI_LONG,
                input: 4.0,
                output: 18.0,
                cache_read: 0.40,
            }),
        ),
    ),
    ("gemini-4-carbon", Price::gemini(4.0, 0.20, 20.0, None)),
    ("gemini-3-flash-preview", Price::gemini(0.50, 0.05, 3.0, None)),
];

/// The model name without the long-context mark: what a session shows as its model.
pub fn base_model(model: &str) -> &str {
    model.strip_suffix(LONG_TIER).unwrap_or(model)
}

/// The name a request's usage is counted under: the model, marked when the request was above the model's
/// long-context threshold. A model without such a tier keeps its name.
pub fn tiered_model(model: &str, request_input: u64) -> String {
    match find(model).and_then(|(_, price)| price.long.as_ref()) {
        Some(long) if request_input > long.above => format!("{model}{LONG_TIER}"),
        _ => model.to_string(),
    }
}

fn find(model: &str) -> Option<&'static (&'static str, Price)> {
    let model = normalize_model(model);
    PRICES.iter().find(|(id, _)| *id == model)
}

/// The id the price list knows a model by: without a `[1m]` or `[long]` mark, without the `vendor/` prefix some
/// tools put in front, and without a trailing release date.
pub(crate) fn normalize_model(model: &str) -> &str {
    let model = model.split('[').next().unwrap_or(model);
    let model = model.rsplit('/').next().unwrap_or(model);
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
    let (id, price) = find(model)?;
    let row = price_line(id, price, model.ends_with(LONG_TIER));
    let per_token = |tokens: u64, per_million: f64| tokens as f64 * per_million / 1_000_000.0;
    Some(CostParts {
        input: per_token(usage.input, row.input),
        output: per_token(usage.output, row.output),
        cache_read: per_token(usage.cache_read, row.cache_read),
        cache_write: per_token(usage.cache_write_5m, row.cache_write_5m.unwrap_or(0.0))
            + per_token(usage.cache_write_1h, row.cache_write_1h.unwrap_or(0.0)),
    })
}

/// One line of the price list the estimates use, in US dollars per million tokens.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    /// The model's id; a long-context line carries the [`LONG_TIER`] mark.
    pub model: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// `None` where the vendor does not bill cache writes.
    pub cache_write_5m: Option<f64>,
    pub cache_write_1h: Option<f64>,
    /// On a long-context line: the input tokens a request must exceed for these prices to apply.
    pub long_above: Option<u64>,
}

fn price_line(model: &str, price: &Price, long: bool) -> PriceRow {
    let (input, output, cache_read, long_above) = match price.long.as_ref().filter(|_| long) {
        Some(long) => (long.input, long.output, long.cache_read, Some(long.above)),
        None => (price.input, price.output, price.cache_read, None),
    };
    PriceRow {
        model: if long_above.is_some() {
            format!("{model}{LONG_TIER}")
        } else {
            model.to_string()
        },
        input,
        output,
        cache_read,
        cache_write_5m: price.cache_write.map(|(short, _)| input * short),
        cache_write_1h: price.cache_write.map(|(_, long)| input * long),
        long_above,
    }
}

/// The whole price list, for showing which prices an estimate was made with. A model with a long-context tier has
/// two lines.
pub fn price_table() -> Vec<PriceRow> {
    PRICES
        .iter()
        .flat_map(|(model, price)| {
            let long = price.long.as_ref().map(|_| price_line(model, price, true));
            std::iter::once(price_line(model, price, false)).chain(long)
        })
        .collect()
}

/// The line of the price list a model's estimate is made with; `None` for a model without a known price.
pub fn price_row(model: &str) -> Option<PriceRow> {
    find(model).map(|(id, price)| price_line(id, price, model.ends_with(LONG_TIER)))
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
        assert_eq!(
            price_row("claude-opus-5-5[1m]").map(|row| row.model).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(price_row("mystery-1"), None);
    }

    #[test]
    fn tells_a_total_that_only_grew() {
        let total = Usage {
            input: 10,
            output: 5,
            cache_read: 100,
            ..Usage::default()
        };
        assert!(total.covers(&total));
        assert!(total.covers(&Usage::default()));
        assert!(Usage { input: 11, ..total }.covers(&total));
        assert!(
            !Usage {
                cache_read: 99,
                input: 500,
                ..total
            }
            .covers(&total),
            "one part below is enough"
        );
        assert!(!Usage::default().covers(&total));
        assert!(!total.covers(&Usage {
            cache_write_1h: 1,
            ..total
        }));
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
        let long_tiers = PRICES.iter().filter(|(_, price)| price.long.is_some()).count();
        assert_eq!(table.len(), PRICES.len() + long_tiers, "a long-context tier is a line of its own");
        let opus = table.iter().find(|row| row.model == "claude-opus-5-5").unwrap();
        assert_eq!((opus.input, opus.output, opus.cache_read), (4.0, 20.0, 0.20));
        assert_eq!((opus.cache_write_5m, opus.cache_write_1h), (Some(5.0), Some(8.0)));
    }

    #[test]
    fn prices_openai_and_gemini_models_with_their_long_context_tiers() {
        let million = Usage {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            ..Usage::default()
        };
        assert_eq!(cost_usd("gpt-6-astra", &million), Some(10.0 + 50.0 + 1.0));
        assert_eq!(
            cost_usd("gpt-6-astra[long]", &million),
            Some(20.0 + 75.0 + 2.0),
            "input 2x, output 1.5x"
        );
        assert_eq!(
            cost_usd("openai/gpt-6.1-sol", &million),
            Some(2.0 + 10.0 + 0.10),
            "a vendor prefix is ignored"
        );
        assert_eq!(cost_usd("gpt-6-luna", &million), Some(0.10 + 0.50 + 0.01));
        assert_eq!(cost_usd("gemini-3.1-pro-preview", &million), Some(2.0 + 12.0 + 0.20));
        assert_eq!(cost_usd("gemini-3.1-pro-preview[long]", &million), Some(4.0 + 18.0 + 0.40));
        assert_eq!(cost_usd("gemini-3-flash-preview", &million), Some(0.50 + 3.0 + 0.05));
        assert_eq!(cost_usd("gemini-2.5-pro", &million), None, "no price is known for it");
        assert_eq!(cost_usd("coder-model", &million), None);

        // The tier is chosen per request, by the input the request carried.
        assert_eq!(tiered_model("gpt-6-astra", 272_000), "gpt-6-astra");
        assert_eq!(tiered_model("gpt-6-astra", 272_001), "gpt-6-astra[long]");
        assert_eq!(tiered_model("gemini-3.1-pro-preview", 200_001), "gemini-3.1-pro-preview[long]");
        assert_eq!(tiered_model("gemini-4-carbon", 900_000), "gemini-4-carbon", "no long tier");
        assert_eq!(tiered_model("claude-opus-5-5", 900_000), "claude-opus-5-5");
        assert_eq!(tiered_model("mystery-1", 900_000), "mystery-1");
        assert_eq!(base_model("gpt-6-astra[long]"), "gpt-6-astra");
        assert_eq!(base_model("claude-opus-5-5[1m]"), "claude-opus-5-5[1m]");

        // Cache writes are not billed by these vendors, and a long tier is its own line of the price list.
        let cache_write = Usage {
            cache_write_5m: 1_000_000,
            cache_write_1h: 1_000_000,
            ..Usage::default()
        };
        assert_eq!(cost_usd("gpt-6-astra", &cache_write), Some(0.0));
        let long = price_row("gpt-6-astra[long]").unwrap();
        assert_eq!(
            (long.model.as_str(), long.input, long.long_above),
            ("gpt-6-astra[long]", 20.0, Some(272_000))
        );
        assert_eq!((long.cache_write_5m, long.cache_write_1h), (None, None));
        let table = price_table();
        assert_eq!(table.iter().filter(|row| row.model.starts_with("gpt-6-astra")).count(), 2);
        assert_eq!(table.iter().filter(|row| row.model.starts_with("gemini-4-carbon")).count(), 1);
        assert!(table.iter().all(|row| row.long_above.is_some() == row.model.ends_with(LONG_TIER)));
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
