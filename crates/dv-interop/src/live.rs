//! Live database connections in exports and imports: a dataset over a Postgres or
//! MySQL/MariaDB source is written as a query Power BI or Tableau runs against the server,
//! instead of a CSV snapshot. Passwords are never written: the tool asks for them.

use std::collections::HashMap;

use dv_core::{DbKind, Report, SourceKind};

/// Where a database is, without its password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTarget {
    pub kind: DbKind,
    pub server: String,
    pub port: Option<u16>,
    pub database: String,
    pub user: Option<String>,
}

impl LiveTarget {
    /// `server` or `server:port`.
    pub fn address(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.server),
            None => self.server.clone(),
        }
    }

    /// A connection string for this target without a password, for the user to complete.
    pub fn connection_hint(&self) -> String {
        let db_key = match self.kind {
            DbKind::Postgres => "dbname",
            _ => "database",
        };
        let mut parts = vec![format!("host={}", self.server)];
        if let Some(port) = self.port {
            parts.push(format!("port={port}"));
        }
        parts.push(format!("{db_key}={}", self.database));
        if let Some(user) = &self.user {
            parts.push(format!("user={user}"));
        }
        parts.push("password=...".into());
        parts.join(" ")
    }
}

/// Reads a Postgres or MySQL connection string (`key=value` pairs, or a
/// `postgresql://` / `mysql://` URL). The password, if any, is ignored.
pub fn parse_target(kind: DbKind, text: &str) -> Result<LiveTarget, String> {
    let mut pairs: HashMap<String, String> = HashMap::new();
    let trimmed = text.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        if !matches!(scheme, "postgres" | "postgresql" | "mysql" | "mariadb") {
            return Err(format!("a {scheme}:// connection string"));
        }
        let rest = rest.split(['?', '#']).next().unwrap_or("");
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host_port = match authority.rsplit_once('@') {
            Some((user_info, host)) => {
                let user = user_info.split(':').next().unwrap_or("");
                if !user.is_empty() {
                    pairs.insert("user".into(), user.into());
                }
                host
            }
            None => authority,
        };
        match host_port.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => {
                pairs.insert("host".into(), h.into());
                pairs.insert("port".into(), p.into());
            }
            _ => {
                pairs.insert("host".into(), host_port.into());
            }
        }
        if !path.is_empty() {
            pairs.insert("dbname".into(), path.into());
        }
    } else {
        let mut chars = trimmed.chars().peekable();
        loop {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let key: String = chars
                .by_ref()
                .take_while(|c| *c != '=')
                .collect::<String>()
                .trim()
                .to_ascii_lowercase();
            if key.is_empty() {
                break;
            }
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let mut value = String::new();
            if chars.peek() == Some(&'\'') {
                chars.next();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => value.extend(chars.next()),
                        '\'' => break,
                        c => value.push(c),
                    }
                }
            } else {
                while let Some(c) = chars.peek() {
                    if c.is_whitespace() {
                        break;
                    }
                    value.push(*c);
                    chars.next();
                }
            }
            pairs.insert(key, value);
        }
    }
    let get = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| pairs.get(*k).filter(|v| !v.is_empty()).cloned())
    };
    let database =
        get(&["dbname", "database", "db"]).ok_or("the connection string names no database")?;
    let port = match get(&["port"]) {
        Some(p) => Some(
            p.parse::<u16>()
                .map_err(|_| format!("port '{p}' is not a number"))?,
        ),
        None => None,
    };
    Ok(LiveTarget {
        kind,
        server: get(&["host", "hostaddr", "server"]).unwrap_or_else(|| "localhost".into()),
        port,
        database,
        user: get(&["user", "username"]),
    })
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    /// A double-quoted (or MySQL back-quoted) identifier, unescaped.
    Quoted(String),
    Str(String),
    Space(String),
    Punct(char),
}

fn tokenize(sql: &str, backticks: bool) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Space(chars[start..i].iter().collect()));
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.push(Tok::Space(chars[start..i].iter().collect()));
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            let start = i;
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            out.push(Tok::Space(chars[start..i].iter().collect()));
        } else if c == '\'' || c == '"' || (backticks && c == '`') {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("an unclosed quote".into()),
                    Some(q) if *q == c => {
                        if chars.get(i + 1) == Some(&c) {
                            text.push(c);
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    }
                    Some(other) => {
                        text.push(*other);
                        i += 1;
                    }
                }
            }
            out.push(if c == '\'' {
                Tok::Str(text)
            } else {
                Tok::Quoted(text)
            });
        } else if c.is_alphanumeric() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            out.push(Tok::Word(chars[start..i].iter().collect()));
        } else {
            out.push(Tok::Punct(c));
            i += 1;
        }
    }
    Ok(out)
}

fn ident_name(tok: &Tok) -> Option<&str> {
    match tok {
        Tok::Word(w) => Some(w),
        Tok::Quoted(q) => Some(q),
        _ => None,
    }
}

fn is_keyword(tok: &Tok, word: &str) -> bool {
    matches!(tok, Tok::Word(w) if w.eq_ignore_ascii_case(word))
}

fn quote(kind: DbKind, name: &str) -> String {
    match kind {
        DbKind::Mysql => format!("`{}`", name.replace('`', "``")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// Rewrites a dataset's DuckDB SQL over the database source `source` as SQL the database
/// itself runs: `"source"."table"` becomes `table`, and for MySQL identifiers are
/// back-quoted. Fails on syntax only DuckDB has, or on reading other relations of the report.
pub fn to_native(
    sql: &str,
    source: &str,
    kind: DbKind,
    other_relations: &[&str],
) -> Result<String, String> {
    let toks = tokenize(sql, false)?;
    let code: Vec<&Tok> = toks
        .iter()
        .filter(|t| !matches!(t, Tok::Space(_)))
        .collect();
    for pair in code.windows(2) {
        if matches!(pair, [Tok::Punct(':'), Tok::Punct(':')]) {
            return Err("'::' casts are DuckDB syntax".into());
        }
    }
    for (index, tok) in code.iter().enumerate() {
        let next = code.get(index + 1);
        let duck_only = (is_keyword(tok, "group") || is_keyword(tok, "order"))
            && code.get(index + 2).is_some_and(|t| is_keyword(t, "all"))
            || is_keyword(tok, "exclude") && next.is_some_and(|t| **t == Tok::Punct('('))
            || is_keyword(tok, "qualify")
            || is_keyword(tok, "columns") && next.is_some_and(|t| **t == Tok::Punct('('))
            || kind == DbKind::Mysql && is_keyword(tok, "ilike");
        if duck_only {
            return Err(format!(
                "'{}' is not supported by the database",
                ident_name(tok).unwrap_or_default()
            ));
        }
        if (is_keyword(tok, "from") || is_keyword(tok, "join"))
            && let Some(name) = next.and_then(|t| ident_name(t))
            && code.get(index + 2) != Some(&&Tok::Punct('.'))
            && other_relations.iter().any(|r| r.eq_ignore_ascii_case(name))
        {
            return Err(format!("it reads '{name}', which is not in the database"));
        }
    }

    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        let tok = &toks[i];
        // `"source" . "table"` (no spaces allowed around the dot here, as DuckDB prints it)
        if ident_name(tok).is_some_and(|n| n == source)
            && toks.get(i + 1) == Some(&Tok::Punct('.'))
            && let Some(table) = toks.get(i + 2).and_then(ident_name)
        {
            out.push_str(&quote(kind, table));
            i += 3;
            continue;
        }
        if let Some(name) = ident_name(tok)
            && other_relations.contains(&name)
            && toks.get(i + 1) == Some(&Tok::Punct('.'))
        {
            return Err(format!("it reads '{name}', which is not in the database"));
        }
        match tok {
            Tok::Word(w) => out.push_str(w),
            Tok::Quoted(q) => out.push_str(&quote(kind, q)),
            Tok::Str(s) => {
                out.push('\'');
                out.push_str(&s.replace('\'', "''"));
                out.push('\'');
            }
            Tok::Space(s) => out.push_str(s),
            Tok::Punct(c) => out.push(*c),
        }
        i += 1;
    }
    Ok(out)
}

/// The reverse of [`to_native`]: SQL written for the database, as DuckDB SQL over the
/// database source `source`. Each table after `FROM` or `JOIN` (and in a `FROM` list) is
/// qualified with the source; a schema in front of it is dropped.
pub fn from_native(sql: &str, source: &str, kind: DbKind) -> Result<String, String> {
    let toks = tokenize(sql, kind == DbKind::Mysql)?;
    let duck_quote = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    let mut out = String::new();
    let mut expect_table = false;
    let mut in_from = false;
    let mut depth = 0i32;
    let mut from_depth = 0i32;
    let mut i = 0;
    while i < toks.len() {
        let tok = &toks[i];
        if expect_table && let Some(first) = ident_name(tok) {
            // schema.table or table
            let mut table = first.to_string();
            let mut j = i + 1;
            if toks.get(j) == Some(&Tok::Punct('.'))
                && let Some(t) = toks.get(j + 1).and_then(ident_name)
            {
                table = t.to_string();
                j += 2;
            }
            out.push_str(&duck_quote(source));
            out.push('.');
            out.push_str(&duck_quote(&table));
            expect_table = false;
            i = j;
            continue;
        }
        match tok {
            Tok::Space(s) => {
                out.push_str(s);
                i += 1;
                continue;
            }
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth < from_depth {
                    in_from = false;
                }
            }
            Tok::Punct(',') if in_from && depth == from_depth => {
                expect_table = true;
                out.push(',');
                i += 1;
                continue;
            }
            _ => {}
        }
        expect_table = false;
        if is_keyword(tok, "from") || is_keyword(tok, "join") {
            expect_table = true;
            if is_keyword(tok, "from") {
                in_from = true;
                from_depth = depth;
            }
        } else if in_from
            && depth == from_depth
            && [
                "where", "group", "order", "having", "limit", "union", "on", "using",
            ]
            .iter()
            .any(|k| is_keyword(tok, k))
        {
            in_from = false;
        }
        match tok {
            Tok::Word(w) => out.push_str(w),
            Tok::Quoted(q) => out.push_str(&duck_quote(q)),
            Tok::Str(s) => {
                out.push('\'');
                out.push_str(&s.replace('\'', "''"));
                out.push('\'');
            }
            Tok::Space(s) => out.push_str(s),
            Tok::Punct(c) => out.push(*c),
        }
        i += 1;
    }
    Ok(out)
}

/// A dataset written as a live query.
#[derive(Debug, Clone)]
pub(crate) struct LiveTable {
    pub target: LiveTarget,
    /// The query in the database's own SQL.
    pub sql: String,
    /// `(name, type)` as [`crate::DatasetColumns`] gives them; empty when unknown.
    pub columns: Vec<(String, String)>,
}

/// Live tables by the name of the source that stands for them in the rewritten report.
pub(crate) type LiveTables = HashMap<String, LiveTable>;

/// Picks the datasets of `report` that can be live queries, and returns the report with each
/// of them reading a stand-in database source of the same name plus `_live`, the tables
/// behind those sources, and a warning for each dataset that could not be made live.
pub(crate) fn plan(
    report: &Report,
    targets: crate::ConnectionTargets<'_>,
    columns: Option<crate::DatasetColumns<'_>>,
) -> (Report, LiveTables, Vec<String>) {
    let mut out = report.clone();
    let mut tables = LiveTables::new();
    let mut warnings = Vec::new();
    let relations: Vec<&str> = report
        .sources
        .iter()
        .map(|s| s.name.as_str())
        .chain(report.datasets.iter().map(|d| d.name.as_str()))
        .collect();
    for dataset in &report.datasets {
        let Some(sql) = &dataset.sql else { continue };
        let Some(source) = report.sources.iter().find(|s| s.name == dataset.source) else {
            continue;
        };
        let SourceKind::Database { kind, connection } = &source.kind else {
            continue;
        };
        if !matches!(kind, DbKind::Postgres | DbKind::Mysql) {
            continue;
        }
        let fail = |warnings: &mut Vec<String>, why: String| {
            warnings.push(format!(
                "dataset '{}' could not keep a live connection ({why}): its rows were saved instead",
                dataset.name
            ))
        };
        let Some(text) = targets(connection) else {
            fail(
                &mut warnings,
                format!("connection '{connection}' is not configured"),
            );
            continue;
        };
        let target = match parse_target(*kind, &text) {
            Ok(t) => t,
            Err(why) => {
                fail(&mut warnings, why);
                continue;
            }
        };
        let others: Vec<&str> = relations
            .iter()
            .copied()
            .filter(|r| *r != source.name)
            .collect();
        let native = match to_native(sql, &source.name, *kind, &others) {
            Ok(n) => n,
            Err(why) => {
                fail(&mut warnings, why);
                continue;
            }
        };
        let columns = match columns.map(|describe| describe(&dataset.name)) {
            Some(Ok(c)) => c,
            Some(Err(why)) => {
                fail(
                    &mut warnings,
                    format!("its columns could not be read: {why}"),
                );
                continue;
            }
            None => Vec::new(),
        };
        let mut name = format!("{}_live", dataset.name);
        while relations.contains(&name.as_str()) || tables.contains_key(&name) {
            name.push('_');
        }
        out.sources.push(dv_core::Source {
            name: name.clone(),
            kind: SourceKind::Database {
                kind: *kind,
                connection: connection.clone(),
            },
        });
        if let Some(d) = out.datasets.iter_mut().find(|d| d.name == dataset.name) {
            d.source = name.clone();
            d.sql = None;
        }
        tables.insert(
            name,
            LiveTable {
                target,
                sql: native,
                columns,
            },
        );
    }
    (out, tables, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_strings_are_read_without_their_password() {
        let t = parse_target(
            DbKind::Postgres,
            "host=db.example.com port=5433 dbname=shop user=reader password='p w'",
        )
        .unwrap();
        assert_eq!(t.address(), "db.example.com:5433");
        assert_eq!(t.database, "shop");
        assert_eq!(t.user.as_deref(), Some("reader"));
        assert!(!t.connection_hint().contains("p w"));
        let u = parse_target(
            DbKind::Postgres,
            "postgresql://me:secret@h:6000/sales?sslmode=require",
        )
        .unwrap();
        assert_eq!(
            (u.server.as_str(), u.port, u.database.as_str()),
            ("h", Some(6000), "sales")
        );
        let m = parse_target(
            DbKind::Mysql,
            "host=127.0.0.1 user=root password=x database=shop",
        )
        .unwrap();
        assert_eq!(
            (m.address(), m.database),
            ("127.0.0.1".to_string(), "shop".to_string())
        );
        assert!(parse_target(DbKind::Mysql, "host=x").is_err());
    }

    #[test]
    fn sql_is_rewritten_for_the_database_and_back() {
        let sql = r#"SELECT o.*, 'a "b" ''c''' AS t FROM "my"."orders" o JOIN "my"."regions" r ON o.region = r.region WHERE "units" > 2"#;
        let mysql = to_native(sql, "my", DbKind::Mysql, &["other"]).unwrap();
        assert_eq!(
            mysql,
            r#"SELECT o.*, 'a "b" ''c''' AS t FROM `orders` o JOIN `regions` r ON o.region = r.region WHERE `units` > 2"#
        );
        let pg = to_native(sql, "my", DbKind::Postgres, &[]).unwrap();
        assert!(pg.contains(r#"FROM "orders" o JOIN "regions" r"#));
        let back = from_native(&mysql, "my", DbKind::Mysql).unwrap();
        assert_eq!(back, sql);
        assert_eq!(
            from_native(
                "select * from public.orders a, regions where 1=1",
                "pg",
                DbKind::Postgres
            )
            .unwrap(),
            r#"select * from "pg"."orders" a, "pg"."regions" where 1=1"#
        );
        assert_eq!(
            from_native("SELECT * FROM (SELECT * FROM t) x", "s", DbKind::Postgres).unwrap(),
            r#"SELECT * FROM (SELECT * FROM "s"."t") x"#
        );
    }

    #[test]
    fn duckdb_only_sql_and_other_relations_stay_snapshots() {
        for sql in [
            r#"SELECT units::double FROM "my"."orders""#,
            r#"SELECT * EXCLUDE (id) FROM "my"."orders""#,
            r#"SELECT region, sum(units) FROM "my"."orders" GROUP BY ALL"#,
            r#"SELECT * FROM "my"."orders" JOIN sales_csv USING (region)"#,
            r#"SELECT * FROM "my"."orders" JOIN "sales_csv"."x" USING (region)"#,
        ] {
            assert!(
                to_native(sql, "my", DbKind::Mysql, &["sales_csv"]).is_err(),
                "{sql}"
            );
        }
        assert!(
            to_native(
                r#"SELECT * FROM "my"."t" WHERE a ILIKE 'x'"#,
                "my",
                DbKind::Postgres,
                &[]
            )
            .is_ok()
        );
        assert!(
            to_native(
                r#"SELECT * FROM "my"."t" WHERE a ILIKE 'x'"#,
                "my",
                DbKind::Mysql,
                &[]
            )
            .is_err()
        );
    }
}
