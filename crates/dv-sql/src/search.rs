//! Full-text search over a dataset, ranked by BM25 (DuckDB's `fts` extension).
//!
//! The search box in the data panel finds rows across a dataset's text columns. DuckDB builds
//! its index over a table, so the dataset is first copied into a table with a row number. The
//! desktop engine and the browser run the same statements.

use crate::{quote_ident, quote_literal};

/// The table a dataset's search index is built over.
pub fn index_table(dataset: &str) -> String {
    format!("__search_{dataset}")
}

/// Statements that (re)build the search index of `dataset` over its `text_columns`.
/// Run them once per dataset version; [`query_sql`] then searches it.
pub fn index_sql(dataset: &str, text_columns: &[String]) -> Vec<String> {
    let table = index_table(dataset);
    let columns = text_columns
        .iter()
        .map(|c| quote_literal(c))
        .collect::<Vec<_>>()
        .join(", ");
    vec![
        format!(
            "CREATE OR REPLACE TABLE {} AS SELECT row_number() OVER () AS __row, * FROM {}",
            quote_ident(&table),
            quote_ident(dataset)
        ),
        format!(
            "PRAGMA create_fts_index({}, '__row', {columns}, stemmer = 'english', overwrite = 1)",
            quote_literal(&table)
        ),
    ]
}

/// The rows of `dataset` matching `query`, best first, at most `limit`, with a `score` column.
pub fn query_sql(dataset: &str, query: &str, limit: u32) -> String {
    let table = index_table(dataset);
    format!(
        "SELECT * EXCLUDE (__row) FROM (SELECT *, {}.match_bm25(__row, {}) AS score FROM {}) \
         WHERE score IS NOT NULL ORDER BY score DESC, __row LIMIT {limit}",
        quote_ident(&format!("fts_main_{table}")),
        quote_literal(query),
        quote_ident(&table),
    )
}

/// The distinct values of `column`, for choosing a filter's value: those containing `text` in any
/// letter case, ones that start with it first, then the most common. Columns `value` (as text)
/// and `count` (rows), at most `limit` rows. Empty (NULL) values are left out.
pub fn values_sql(dataset: &str, column: &str, text: &str, limit: u32) -> String {
    let value = format!("CAST({} AS VARCHAR)", quote_ident(column));
    let text = quote_literal(&text.to_lowercase());
    format!(
        "SELECT {value} AS value, count(*) AS count FROM {} WHERE contains(lower({value}), {text}) \
         GROUP BY 1 ORDER BY starts_with(lower(value), {text}) DESC, 2 DESC, 1 LIMIT {limit}",
        quote_ident(dataset)
    )
}

/// Whether a DuckDB column type holds text the index can search.
pub fn is_text_type(data_type: &str) -> bool {
    let t = data_type.to_ascii_uppercase();
    t == "VARCHAR" || t.starts_with("VARCHAR(") || t == "TEXT" || t == "STRING"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_quote_names_and_the_query() {
        let index = index_sql("my data", &["note".into(), "it's".into()]);
        assert_eq!(
            index[0],
            "CREATE OR REPLACE TABLE \"__search_my data\" AS SELECT row_number() OVER () AS __row, * FROM \"my data\""
        );
        assert!(index[1].contains("'note', 'it''s'"));
        let query = query_sql("my data", "o'brien", 50);
        assert!(query.contains("\"fts_main___search_my data\".match_bm25(__row, 'o''brien')"));
        assert!(query.ends_with("LIMIT 50"));
        assert!(is_text_type("varchar") && !is_text_type("INTEGER"));
    }
}
