//! Validation of a dataset's `sql` query.
//!
//! `.dvz` files may come from other people, so a dataset query is not trusted as SQL
//! text. DuckDB parses it (`json_serialize_sql`, which only accepts SELECT statements)
//! and the syntax tree is checked before the query runs:
//!
//! - exactly one statement, a SELECT (with joins, CTEs, subqueries, UNION, windows);
//! - tables are the report's own relations (sources, datasets, CTEs) or a database
//!   source's tables (`"source"."table"`); no catalog-qualified names, no table
//!   functions (`read_csv`, `read_text`, `glob`, ...), no recursive CTEs;
//! - functions come from the calculated-field allowlist plus the aggregates and window
//!   functions below; no parameters, no qualified function names.
//!
//! This stops a shared report from writing files (`COPY`), reading arbitrary files,
//! attaching databases, changing settings or reaching the network.

use std::collections::HashSet;

use serde_json::Value;

use crate::SqlError;
use crate::calc::{ALLOWED_FUNCTIONS, ALLOWED_OPERATORS, MAX_DEPTH, check_type, empty_or_null};

/// Longest accepted dataset query, in characters.
pub const MAX_QUERY_CHARS: usize = 20_000;

/// Aggregate, window and clock functions allowed in dataset queries on top of the
/// calculated-field functions, by DuckDB's lowercase name.
pub const QUERY_FUNCTIONS: &[&str] = &[
    // Aggregates
    "count",
    "count_star",
    "sum",
    "avg",
    "mean",
    "min",
    "max",
    "median",
    "mode",
    "stddev",
    "stddev_samp",
    "stddev_pop",
    "variance",
    "var_samp",
    "var_pop",
    "quantile",
    "quantile_cont",
    "quantile_disc",
    "approx_count_distinct",
    "string_agg",
    "first",
    "last",
    "any_value",
    "arg_min",
    "arg_max",
    "min_by",
    "max_by",
    "bool_and",
    "bool_or",
    "corr",
    "covar_pop",
    "covar_samp",
    // Window functions
    "row_number",
    "rank",
    "dense_rank",
    "percent_rank",
    "cume_dist",
    "ntile",
    "lag",
    "lead",
    "first_value",
    "last_value",
    "nth_value",
    // The clock: fine in a query that is re-run on refresh
    "current_date",
    "current_timestamp",
    "now",
    "today",
    // Text matching
    "regexp_matches",
    "regexp_replace",
    "regexp_extract",
    "split_part",
];

/// What a dataset query may read: relations in the main schema (sources and
/// datasets) and the schemas of database sources.
#[derive(Debug, Default, Clone)]
pub struct Known {
    /// Relation names, lowercase.
    pub relations: HashSet<String>,
    /// Database source schemas, lowercase.
    pub schemas: HashSet<String>,
}

/// Rejects text that cannot be a query, before parsing.
pub fn precheck(dataset: &str, sql: &str) -> Result<(), SqlError> {
    if sql.trim().is_empty() {
        return Err(fail(dataset, "the query is empty".to_string()));
    }
    if sql.chars().count() > MAX_QUERY_CHARS {
        return Err(fail(
            dataset,
            format!("the query is longer than {MAX_QUERY_CHARS} characters"),
        ));
    }
    if sql
        .chars()
        .any(|c| c == '\0' || (c.is_control() && !c.is_whitespace()))
    {
        return Err(fail(
            dataset,
            "control characters are not allowed".to_string(),
        ));
    }
    Ok(())
}

/// The SQL that asks DuckDB to parse `sql`; its single text result goes to [`verify`].
pub fn parse_query(sql: &str) -> String {
    format!("SELECT json_serialize_sql({})", crate::quote_literal(sql))
}

/// Checks the parse tree DuckDB returned (`json_serialize_sql`).
pub fn verify(dataset: &str, serialized: &str, known: &Known) -> Result<(), SqlError> {
    let root: Value = serde_json::from_str(serialized)
        .map_err(|e| fail(dataset, format!("cannot read the parsed query: {e}")))?;
    if root["error"] == Value::Bool(true) {
        let message = root["error_message"].as_str().unwrap_or("syntax error");
        let reason = if message.contains("Only SELECT statements") {
            "only a single SELECT query is allowed".to_string()
        } else {
            format!("invalid query: {}", crate::calc::friendly_reason(message))
        };
        return Err(fail(dataset, reason));
    }
    let statements = root["statements"]
        .as_array()
        .filter(|s| s.len() == 1)
        .ok_or_else(|| fail(dataset, "only a single SELECT query is allowed".to_string()))?;
    let statement = &statements[0];
    if !empty_or_null(&statement["named_param_map"]) {
        return Err(fail(dataset, "parameters are not allowed".to_string()));
    }
    let mut ctes = HashSet::new();
    collect_ctes(&statement["node"], &mut ctes, 0);
    let walker = Walker { known, ctes: &ctes };
    walker
        .walk(&statement["node"], 0)
        .map_err(|reason| fail(dataset, reason))
}

fn fail(dataset: &str, reason: String) -> SqlError {
    SqlError::InvalidSpec(format!("dataset '{dataset}' sql: {reason}"))
}

/// Every CTE name defined anywhere in the query, lowercase.
fn collect_ctes(value: &Value, out: &mut HashSet<String>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match value {
        Value::Object(map) => {
            if let Some(entries) = map.get("cte_map").and_then(|c| c["map"].as_array()) {
                for entry in entries {
                    if let Some(key) = entry["key"].as_str() {
                        out.insert(key.to_ascii_lowercase());
                    }
                }
            }
            for child in map.values() {
                collect_ctes(child, out, depth + 1);
            }
        }
        Value::Array(items) => items.iter().for_each(|i| collect_ctes(i, out, depth + 1)),
        _ => {}
    }
}

struct Walker<'a> {
    known: &'a Known,
    ctes: &'a HashSet<String>,
}

impl Walker<'_> {
    fn walk(&self, value: &Value, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("the query is nested too deeply".to_string());
        }
        match value {
            Value::Object(map) => {
                if let Some(class) = map.get("class").and_then(Value::as_str) {
                    self.check_expression(class, value)?;
                } else if let Some(kind) = map.get("type").and_then(Value::as_str) {
                    self.check_typed(kind, value)?;
                }
                for child in map.values() {
                    self.walk(child, depth + 1)?;
                }
                Ok(())
            }
            Value::Array(items) => items.iter().try_for_each(|i| self.walk(i, depth + 1)),
            _ => Ok(()),
        }
    }

    /// Query nodes and table references (objects with a `type` but no `class`).
    fn check_typed(&self, kind: &str, node: &Value) -> Result<(), String> {
        match kind {
            "BASE_TABLE" => self.check_table(node),
            "TABLE_FUNCTION" => {
                let name = node["function"]["function_name"].as_str().unwrap_or("");
                Err(format!("table function '{name}' is not allowed"))
            }
            "RECURSIVE_CTE_NODE" => Err("recursive queries are not allowed".to_string()),
            "PIVOT" | "SHOW_REF" | "COLUMN_DATA" | "DELIM_GET" => {
                Err(format!("'{}' is not allowed", kind.to_ascii_lowercase()))
            }
            _ => Ok(()),
        }
    }

    fn check_table(&self, node: &Value) -> Result<(), String> {
        let text = |key: &str| node[key].as_str().unwrap_or("").to_string();
        let (catalog, schema, table) = (
            text("catalog_name"),
            text("schema_name"),
            text("table_name"),
        );
        if !node["at_clause"].is_null() {
            return Err("AT clauses are not allowed".to_string());
        }
        if !catalog.is_empty() {
            return Err(format!(
                "catalog-qualified table '{catalog}.{schema}.{table}' is not allowed"
            ));
        }
        let lower = |s: &str| s.to_ascii_lowercase();
        if schema.is_empty() {
            let name = lower(&table);
            if self.known.relations.contains(&name) || self.ctes.contains(&name) {
                return Ok(());
            }
            return Err(format!(
                "unknown table '{table}' (a query can read the report's sources and datasets)"
            ));
        }
        if self.known.schemas.contains(&lower(&schema)) {
            Ok(())
        } else {
            Err(format!(
                "unknown table '{schema}.{table}' (only database sources can be qualified)"
            ))
        }
    }

    fn check_expression(&self, class: &str, node: &Value) -> Result<(), String> {
        match class {
            "COLUMN_REF" | "CONSTANT" | "COMPARISON" | "CONJUNCTION" | "OPERATOR" | "BETWEEN"
            | "CASE" | "CAST" | "STAR" | "SUBQUERY" | "COLLATE" => Ok(()),
            "TYPE" => check_type(node),
            "FUNCTION" | "WINDOW" => check_function(node),
            "PARAMETER" => Err("parameters are not allowed".to_string()),
            other => Err(format!("'{}' is not allowed", other.to_ascii_lowercase())),
        }
    }
}

fn check_function(node: &Value) -> Result<(), String> {
    let name = node["function_name"].as_str().unwrap_or("");
    if node["export_state"] == Value::Bool(true) {
        return Err(format!("'{name}' is not allowed"));
    }
    let qualified = |key: &str| node[key].as_str().is_some_and(|s| !s.is_empty());
    if qualified("catalog") || qualified("schema") {
        return Err(format!("qualified function name '{name}' is not allowed"));
    }
    if node["is_operator"].as_bool().unwrap_or(false) {
        if ALLOWED_OPERATORS.contains(&name) {
            return Ok(());
        }
        return Err(format!("operator '{name}' is not allowed"));
    }
    let lower = name.to_ascii_lowercase();
    if ALLOWED_FUNCTIONS.contains(&lower.as_str())
        || QUERY_FUNCTIONS.contains(&lower.as_str())
        || crate::geo::SPATIAL_FUNCTIONS.contains(&lower.as_str())
        || crate::ip::IP_FUNCTIONS.contains(&lower.as_str())
    {
        Ok(())
    } else {
        Err(format!(
            "function '{name}' is not allowed (see docs/reports.md for the allowed functions)"
        ))
    }
}
