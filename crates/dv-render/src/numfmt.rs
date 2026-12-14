//! How a field's numbers are written: as money, a percentage or a grouped number, in full or
//! shortened ("$1.2M").
//!
//! A chart's numbers appear in four places, which must agree: text drawn by this crate, the
//! expressions Vega evaluates in the browser ([`expr`]), the app's tables (`formatValue` in
//! app/src/chartText.ts, which follows [`text`] exactly) and Excel ([`excel`]).

use dv_core::{NumberFormat, NumberStyle};

/// Sizes a number is shortened to, largest first.
const UNITS: [(f64, &str); 4] = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
/// An axis shortens numbers from this size whatever the format says: it has no room for more.
const AXIS_UNITS: usize = 3;
/// The smallest of those sizes.
pub(crate) const AXIS_SHORT_FROM: f64 = 1e6;

/// What goes before a currency's amount. A code without a common symbol is written out.
fn symbol(format: &NumberFormat) -> String {
    if format.style != NumberStyle::Currency {
        return String::new();
    }
    let code = format.currency();
    match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "INR" => "₹",
        "KRW" => "₩",
        "AUD" => "A$",
        "CAD" => "CA$",
        "BRL" => "R$",
        "MXN" => "MX$",
        other => return format!("{other} "),
    }
    .to_string()
}

/// How many decimals to write, and whether zeros at the end are dropped.
fn decimals(format: &NumberFormat, shortened: bool, axis: bool) -> (usize, bool) {
    if let Some(d) = format.decimals {
        return (usize::from(d), axis);
    }
    match format.style {
        // Ticks are round numbers; enough digits that close ones never read the same.
        _ if axis => (6, true),
        _ if shortened => (1, true),
        NumberStyle::Currency if matches!(format.currency(), "JPY" | "KRW") => (0, false),
        NumberStyle::Currency => (2, false),
        NumberStyle::Number => (2, true),
        NumberStyle::Percent | NumberStyle::PercentValue => (1, true),
    }
}

/// The units this format shortens to.
fn units(format: &NumberFormat, axis: bool) -> &'static [(f64, &'static str)] {
    if format.style.is_percent() {
        &[]
    } else if format.compact {
        &UNITS
    } else if axis {
        &UNITS[..AXIS_UNITS]
    } else {
        &[]
    }
}

/// A value as text.
pub fn text(format: &NumberFormat, value: f64) -> String {
    write(format, value, false)
}

/// A value as an axis or legend label: shortened when large, without zeros at the end.
pub fn axis_text(format: &NumberFormat, value: f64) -> String {
    write(format, value, true)
}

fn write(format: &NumberFormat, value: f64, axis: bool) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let mut size = value.abs();
    let mut suffix = "";
    if format.style == NumberStyle::Percent {
        size *= 100.0;
    }
    if format.style.is_percent() {
        suffix = "%";
    }
    let unit = units(format, axis).iter().find(|(from, _)| size >= *from);
    if let Some((from, name)) = unit {
        size /= from;
        suffix = name;
    }
    let (places, trim) = decimals(format, unit.is_some(), axis);
    let digits = grouped(size, places, trim);
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{}{digits}{suffix}", symbol(format))
}

/// A positive number with a comma between thousands.
fn grouped(value: f64, places: usize, trim: bool) -> String {
    // A value exactly halfway rounds up, as in the browser; Rust alone would round it to even.
    let text = format!("{:.places$}", value.next_up());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    let fraction = if trim {
        fraction.trim_end_matches('0')
    } else {
        fraction
    };
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// A Vega expression that writes `value` (itself an expression) as [`text`] or [`axis_text`]
/// does. An empty value gives empty text.
pub fn expr(format: &NumberFormat, value: &str, axis: bool) -> String {
    let spec = |shortened: bool| {
        let (places, trim) = decimals(format, shortened, axis);
        format!("',.{places}{}f'", if trim { "~" } else { "" })
    };
    let size = format!("abs({value})");
    let mut amount = match format.style {
        NumberStyle::Percent => format!("format({size} * 100, {}) + '%'", spec(false)),
        NumberStyle::PercentValue => format!("format({size}, {}) + '%'", spec(false)),
        _ => format!("format({size}, {})", spec(false)),
    };
    for (from, name) in units(format, axis).iter().rev() {
        amount = format!(
            "({size} >= {from} ? format({size} / {from}, {}) + '{name}' : {amount})",
            spec(true)
        );
    }
    let symbol = serde_json::Value::from(symbol(format));
    format!("isValid({value}) ? ({value} < 0 ? '-' : '') + {symbol} + {amount} : ''")
}

/// The Excel number format. Cells are never shortened: the workbook keeps the whole value.
pub fn excel(format: &NumberFormat) -> String {
    let (places, _) = decimals(format, false, false);
    let fraction = if places > 0 {
        format!(".{}", "0".repeat(places))
    } else {
        String::new()
    };
    match format.style {
        NumberStyle::Percent => format!("0{fraction}%"),
        // Quoted, the sign is only text: Excel would otherwise multiply by 100.
        NumberStyle::PercentValue => format!("#,##0{fraction}\"%\""),
        _ => {
            let symbol = symbol(format);
            let symbol = if symbol.is_empty() {
                symbol
            } else {
                format!("\"{symbol}\"")
            };
            format!("{symbol}#,##0{fraction}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(style: NumberStyle) -> NumberFormat {
        NumberFormat {
            style,
            ..Default::default()
        }
    }

    // The same cases are in app/src/chartText.test.ts.
    #[test]
    fn values_are_written_by_style() {
        let money = format(NumberStyle::Currency);
        assert_eq!(text(&money, 56015341610.729996), "$56,015,341,610.73");
        assert_eq!(text(&money, -5.0), "-$5.00");
        assert_eq!(text(&money, 999.999), "$1,000.00");
        let plain = format(NumberStyle::Number);
        assert_eq!(text(&plain, 1234.5), "1,234.5");
        assert_eq!(text(&plain, 0.0), "0");
        assert_eq!(text(&format(NumberStyle::Percent), 0.1234), "12.3%");
        let whole = format(NumberStyle::PercentValue);
        assert_eq!(text(&whole, 12.34), "12.3%");
        assert_eq!(text(&whole, -1250.0), "-1,250%");
        assert_eq!(axis_text(&whole, 2_000_000.0), "2,000,000%");
        let code = |c: &str| NumberFormat {
            currency: Some(c.into()),
            ..format(NumberStyle::Currency)
        };
        assert_eq!(text(&code("EUR"), 12.5), "€12.50");
        assert_eq!(text(&code("JPY"), 1250.0), "¥1,250");
        assert_eq!(text(&code("CHF"), 12.5), "CHF 12.50");
        let exact = NumberFormat {
            decimals: Some(0),
            ..money
        };
        assert_eq!(text(&exact, 1234.56), "$1,235");
    }

    #[test]
    fn large_values_shorten_when_asked_and_on_an_axis() {
        let short = NumberFormat {
            compact: true,
            ..format(NumberStyle::Currency)
        };
        assert_eq!(text(&short, 108_909_399_603.08), "$108.9B");
        assert_eq!(text(&short, 2_000_000.0), "$2M");
        assert_eq!(text(&short, 1_250.0), "$1.3K");
        assert_eq!(text(&short, 12.0), "$12.00");
        let money = format(NumberStyle::Currency);
        assert_eq!(axis_text(&money, 1_250_000.0), "$1.25M");
        assert_eq!(axis_text(&money, 500_000.0), "$500,000");
        assert_eq!(axis_text(&money, 0.0), "$0");
    }

    #[test]
    fn excel_formats_keep_the_whole_value() {
        assert_eq!(excel(&format(NumberStyle::Currency)), "\"$\"#,##0.00");
        assert_eq!(excel(&format(NumberStyle::Number)), "#,##0.00");
        assert_eq!(excel(&format(NumberStyle::Percent)), "0.0%");
        assert_eq!(excel(&format(NumberStyle::PercentValue)), "#,##0.0\"%\"");
    }
}
