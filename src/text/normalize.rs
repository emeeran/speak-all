//! Number/symbol normalization for small local models (PRD N-2, §8.11).
//! Remote engines (Edge, gTTS) normalize well themselves, so this is applied only on the local path.

use regex::Regex;
use std::sync::LazyLock;

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

pub fn number_words(n: u64) -> String {
    if n < 20 {
        return ONES[n as usize].into();
    }
    if n < 100 {
        let t = TENS[(n / 10) as usize];
        return if n.is_multiple_of(10) { t.into() } else { format!("{t}-{}", ONES[(n % 10) as usize]) };
    }
    if n < 1000 {
        let rest = n % 100;
        let h = format!("{} hundred", ONES[(n / 100) as usize]);
        return if rest == 0 { h } else { format!("{h} {}", number_words(rest)) };
    }
    for (div, name) in [(1_000_000_000_000u64, "trillion"), (1_000_000_000, "billion"), (1_000_000, "million"), (1000, "thousand")] {
        if n >= div {
            let rest = n % div;
            let head = format!("{} {name}", number_words(n / div));
            return if rest == 0 { head } else { format!("{head} {}", number_words(rest)) };
        }
    }
    n.to_string()
}

fn ordinal_words(n: u64) -> String {
    let w = number_words(n);
    let irregular = [("one", "first"), ("two", "second"), ("three", "third"), ("five", "fifth"), ("eight", "eighth"), ("nine", "ninth"), ("twelve", "twelfth")];
    for (a, b) in irregular {
        if w.ends_with(a) {
            return format!("{}{b}", &w[..w.len() - a.len()]);
        }
    }
    if let Some(stripped) = w.strip_suffix('y') {
        return format!("{stripped}ieth");
    }
    format!("{w}th")
}

fn digits(s: &str) -> String {
    s.chars().filter_map(|c| c.to_digit(10)).map(|d| ONES[d as usize]).collect::<Vec<_>>().join(" ")
}

static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bv(\d+(?:\.\d+){1,3})\b").unwrap());
static CURRENCY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([$€£])(\d[\d,]*)(?:\.(\d{2}))?\b").unwrap());
static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)\s?%").unwrap());
static ORDINAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d+)(st|nd|rd|th)\b").unwrap());
static DECIMAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d+)\.(\d+)\b").unwrap());
static INTEGER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{1,3}(?:,\d{3})+\b|\b\d+\b").unwrap());

fn int_words(s: &str) -> String {
    let clean: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() > 15 {
        return digits(&clean);
    }
    // Years read naturally: 1984 -> nineteen eighty-four
    if clean.len() == 4 && !s.contains(',') {
        let n: u64 = clean.parse().unwrap_or(0);
        if (1100..2000).contains(&n) || (2010..2100).contains(&n) {
            let (a, b) = (n / 100, n % 100);
            return if b == 0 {
                format!("{} hundred", number_words(a))
            } else if b < 10 {
                format!("{} oh {}", number_words(a), number_words(b))
            } else {
                format!("{} {}", number_words(a), number_words(b))
            };
        }
    }
    number_words(clean.parse().unwrap_or(0))
}

/// Expand numbers and symbols for English local synthesis. Other languages pass through.
pub fn normalize_en(text: &str) -> String {
    let t = VERSION.replace_all(text, |c: &regex::Captures| {
        format!("version {}", c[1].split('.').map(int_words).collect::<Vec<_>>().join(" point "))
    });
    let t = CURRENCY.replace_all(&t, |c: &regex::Captures| {
        let unit = match &c[1] {
            "$" => "dollars",
            "€" => "euros",
            _ => "pounds",
        };
        let main = int_words(&c[2]);
        match c.get(3) {
            Some(cents) if cents.as_str() != "00" => format!("{main} {unit} and {} cents", int_words(cents.as_str())),
            _ => format!("{main} {unit}"),
        }
    });
    let t = PERCENT.replace_all(&t, "$1 percent");
    let t = ORDINAL.replace_all(&t, |c: &regex::Captures| ordinal_words(c[1].parse().unwrap_or(0)));
    let t = DECIMAL.replace_all(&t, |c: &regex::Captures| format!("{} point {}", int_words(&c[1]), digits(&c[2])));
    let t = INTEGER.replace_all(&t, |c: &regex::Captures| int_words(&c[0]));
    t.replace('&', " and ").replace(" @ ", " at ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number_words(1234567), "one million two hundred thirty-four thousand five hundred sixty-seven");
        assert_eq!(normalize_en("It costs $3.50"), "It costs three dollars and fifty cents");
        assert_eq!(normalize_en("v2.3.1 released"), "version two point three point one released");
        assert_eq!(normalize_en("the 21st time, 72%"), "the twenty-first time, seventy-two percent");
        assert_eq!(normalize_en("in 1984 and 2026"), "in nineteen eighty-four and twenty twenty-six");
        assert_eq!(normalize_en("pi is 3.14"), "pi is three point one four");
    }
}
