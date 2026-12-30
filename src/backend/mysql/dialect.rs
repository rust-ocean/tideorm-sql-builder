//! The dialect of MySQL and MariaDB.
//!
//! The two differ in JSON equality: MariaDB has `JSON_EQUALS` and no
//! `CAST(.. AS JSON)`, MySQL compares its JSON type with `=`. JSON values are
//! bound as JSON text and read back with `JSON_EXTRACT(?, '$')` where a
//! document is needed, which both servers parse.

use super::{
    MysqlQueryBuilder,
    json::{self, Kind},
};
use crate::backend::bound_sql::bound;
use crate::backend::date_bucket::{BucketInput, BucketZone, DateUnit};
use crate::backend::dialect::{
    ArrayOperator, BoundSql, JsonContainment, JsonExistence, JsonPathStep, SqlDialect, any_element,
    builder_dialect, document, existence_steps, json_path_text, json_text, negated,
    unknown_when_null,
};
use crate::{Value, error::RenderError};

/// MariaDB's query builder and dialect.
///
/// They are MySQL's, but for JSON equality, `RETURNING`, an `ORDER BY`/`LIMIT`
/// on an `UPDATE` that joins other tables, the rows of a `VALUES` list,
/// written without `ROW`, and the shared row lock, `LOCK IN SHARE MODE` with
/// no `OF`.
#[derive(Default, Debug, Clone, Copy)]
pub struct MariaDbDialect;

/// The limit an offset alone takes: the largest MySQL accepts.
const OPEN_LIMIT: &str = "18446744073709551615";

/// One [`SqlDialect`] impl for MySQL and for MariaDB, `$mariadb` telling them apart.
macro_rules! mysql_family_dialect {
    ($dialect:ident, $mariadb:expr) => {
        impl SqlDialect for $dialect {
            builder_dialect!($dialect);

            fn json_equals(
                &self,
                column: &str,
                value: &serde_json::Value,
                negated: bool,
            ) -> BoundSql {
                json_equals(column, value, negated, $mariadb)
            }

            fn json_containment(
                &self,
                column: &str,
                value: &serde_json::Value,
                containment: JsonContainment,
            ) -> BoundSql {
                json_containment(column, value, containment)
            }

            fn json_exists(
                &self,
                column: &str,
                existence: JsonExistence,
                target: &str,
                negated: bool,
            ) -> Result<BoundSql, RenderError> {
                let backend = if $mariadb { "MariaDB" } else { "MySQL" };
                json_exists(column, existence, target, negated, backend)
            }

            fn array_predicate(
                &self,
                column: &str,
                operator: ArrayOperator,
                elements: Vec<Value>,
                _null_allowed: bool,
            ) -> BoundSql {
                array_predicate(column, operator, &elements, $mariadb)
            }

            fn array_append(&self, column: &str, element: Value) -> BoundSql {
                array_append(column, &element)
            }

            fn array_remove(&self, column: &str, _source: &str, element: Value) -> BoundSql {
                array_remove(column, &element, $mariadb)
            }

            fn json_set(
                &self,
                column: &str,
                path: &[JsonPathStep],
                value: &serde_json::Value,
            ) -> BoundSql {
                json_set(column, path, value)
            }

            fn window_default(
                &self,
                function: &str,
                column: &str,
                offset: &str,
                default: &str,
                over: &str,
            ) -> String {
                window_default(function, column, offset, default, over)
            }

            fn open_limit(&self) -> Option<&'static str> {
                Some(OPEN_LIMIT)
            }

            /// MySQL and MariaDB take a `LIMIT` in an `IN` subquery only a
            /// derived table further down.
            fn limit_in_subquery(&self) -> bool {
                false
            }

            fn groups_frames(&self) -> bool {
                false
            }

            fn update_limit(&self) -> bool {
                true
            }

            fn exact_key(&self, column: &str) -> String {
                format!("CAST({column} AS BINARY)")
            }

            fn date_bucket(
                &self,
                value: BoundSql,
                input: BucketInput,
                unit: DateUnit,
                zone: &BucketZone,
            ) -> Result<BoundSql, RenderError> {
                let local = match (input, zone) {
                    (BucketInput::Date, _) | (_, BucketZone::Offset(0)) => value,
                    (_, BucketZone::Offset(minutes)) => {
                        bound!("(", value, format!(" + INTERVAL {minutes} MINUTE)"))
                    }
                    (_, BucketZone::Named(name)) => {
                        let name = self.string_literal(name);
                        bound!("CONVERT_TZ(", value, format!("{FROM_UTC}{name})"))
                    }
                };
                Ok(date_bucket(local, unit))
            }

            fn zone_probes(&self, sql: &str) -> Vec<(String, String)> {
                zone_probes(sql)
            }
        }
    };
}

mysql_family_dialect!(MysqlQueryBuilder, false);
mysql_family_dialect!(MariaDbDialect, true);

/// What stands between the moment and the zone's name in a `CONVERT_TZ`
/// [`SqlDialect::date_bucket`] writes; the driver sets each session to UTC,
/// so a `TIMESTAMP` reads as UTC like a `DATETIME`.
const FROM_UTC: &str = ", '+00:00', ";

fn date_bucket(local: BoundSql, unit: DateUnit) -> BoundSql {
    let format = match unit {
        DateUnit::Day => "%Y-%m-%d",
        DateUnit::Month => "%Y-%m-01",
        DateUnit::Year => "%Y-01-01",
    };
    bound!(
        "CAST(DATE_FORMAT(",
        local,
        format!(", '{format}') AS DATE)")
    )
}

/// `CONVERT_TZ` is NULL for a name the server's time zone tables do not hold,
/// all of them when the tables were never loaded. The probe reads a table, as
/// Vitess can answer a `SELECT` without one in its proxy, by zones of its own.
fn zone_probes(sql: &str) -> Vec<(String, String)> {
    let mut probes: Vec<(String, String)> = Vec::new();
    for tail in sql.split(FROM_UTC).skip(1) {
        let Some((name, _)) = tail
            .strip_prefix('\'')
            .and_then(|tail| tail.split_once('\''))
        else {
            continue;
        };
        if matches!(BucketZone::parse(name), Some(BucketZone::Named(_)))
            && !probes.iter().any(|(probed, _)| probed == name)
        {
            probes.push((
                name.to_string(),
                format!(
                    "SELECT CONVERT_TZ('2000-01-01 00:00:00'{FROM_UTC}'{name}') IS NOT NULL AS known \
                     FROM information_schema.schemata LIMIT 1"
                ),
            ));
        }
    }
    probes
}

/// MySQL compares its JSON type with `=`; a text parameter is cast to it.
/// MariaDB's `JSON_EQUALS` reads a NULL column as the `null` document, so it
/// is made unknown there, matching neither the test nor its negation.
fn json_equals(column: &str, value: &serde_json::Value, negate: bool, mariadb: bool) -> BoundSql {
    let document = json_text(value);
    if mariadb {
        let test = unknown_when_null(
            column,
            bound!(format!("JSON_EQUALS({column}, "), document, ")"),
        );
        let not = if negate { "NOT " } else { "" };
        return bound!(not, "(", test, ")");
    }
    let operator = if negate { "<>" } else { "=" };
    bound!(format!("{column} {operator} CAST("), document, " AS JSON)")
}

fn json_containment(
    column: &str,
    value: &serde_json::Value,
    containment: JsonContainment,
) -> BoundSql {
    match containment {
        JsonContainment::Contains => json::contains(column, value),
        JsonContainment::ContainedBy => json::contained_by(column, value),
    }
}

/// An index of a non-array reads as the value itself here, so each indexed
/// step also checks its parent is an array.
fn json_exists(
    column: &str,
    existence: JsonExistence,
    target: &str,
    negate: bool,
    backend: &str,
) -> Result<BoundSql, RenderError> {
    let steps = existence_steps(existence, target, backend)?;
    let mut sql = bound!(
        format!("JSON_CONTAINS_PATH({column}, 'one', "),
        Value::String(Some(json_path_text(&steps))),
        ")"
    );
    for (index, step) in steps.iter().enumerate() {
        if matches!(step, JsonPathStep::Element(_)) {
            sql.push(" AND ").push(json::guard_sql(
                column,
                Kind::Array,
                json_path_text(&steps[..index]),
            ));
        }
    }
    Ok(negated(sql, negate))
}

/// A JSON array column against a list, each element equal to a listed value as
/// `json_equals` compares them. `JSON_CONTAINS` also takes a value for a part of
/// an element (`{"a": 1}` of `{"a": 1, "b": 2}`, `1` of `[1, 2]`), so it is
/// used only where that cannot happen, or, on MariaDB, for a scalar.
fn array_predicate(
    column: &str,
    operator: ArrayOperator,
    elements: &[Value],
    mariadb: bool,
) -> BoundSql {
    let documents: Vec<serde_json::Value> = elements.iter().map(document).collect();
    let holds = |document: &serde_json::Value| array_holds(column, document, mariadb);
    let bound = match operator {
        ArrayOperator::Contains if !documents.is_empty() => {
            BoundSql::join(documents.iter().map(holds), " AND ")
        }
        ArrayOperator::Contains => json::contains(column, &serde_json::Value::Array(documents)),
        ArrayOperator::Overlaps => any_element(documents.iter().map(holds).collect()),
        // An element is contained in a scalar only when it equals it.
        ArrayOperator::ContainedBy if !documents.iter().any(is_container) => {
            json::contained_by(column, &serde_json::Value::Array(documents))
        }
        ArrayOperator::ContainedBy => {
            let listed = documents
                .iter()
                .map(|document| element_equals(document, mariadb));
            bound!(
                "NOT ",
                element_exists(
                    column,
                    bound!("NOT COALESCE(", BoundSql::join(listed, " OR "), ", FALSE)"),
                )
            )
        }
    };
    bound!(format!("(JSON_TYPE({column}) = 'ARRAY' AND ("), bound, "))")
}

/// An element of the JSON array `column` equals `document`. MariaDB has no
/// `MEMBER OF`, and its `JSON_TABLE` only since 10.6.
fn array_holds(column: &str, document: &serde_json::Value, mariadb: bool) -> BoundSql {
    if !mariadb {
        return bound!(
            "CAST(",
            json_text(document),
            format!(" AS JSON) MEMBER OF({column})")
        );
    }
    if is_container(document) {
        return element_exists(column, element_equals(document, mariadb));
    }
    bound!(
        format!("JSON_CONTAINS({column}, "),
        json_text(document),
        ")"
    )
}

/// An element of the JSON array `column` passes `test`, which reads it as
/// `tideorm_element.v`.
fn element_exists(column: &str, test: BoundSql) -> BoundSql {
    bound!(
        format!(
            "EXISTS (SELECT 1 FROM JSON_TABLE({column}, '$[*]' COLUMNS (v JSON PATH '$')) \
             AS tideorm_element WHERE "
        ),
        test,
        ")"
    )
}

/// `tideorm_element.v`, an element `JSON_TABLE` read, equals `document`; it
/// may read a JSON null as SQL NULL.
fn element_equals(document: &serde_json::Value, mariadb: bool) -> BoundSql {
    let equal = json_equals("tideorm_element.v", document, false, mariadb);
    if document.is_null() {
        return bound!("(tideorm_element.v IS NULL OR ", equal, ")");
    }
    equal
}

fn is_container(document: &serde_json::Value) -> bool {
    document.is_object() || document.is_array()
}

/// The element is bound as its JSON text and read back as JSON, so an object
/// stays an object rather than becoming a string.
fn array_append(column: &str, element: &Value) -> BoundSql {
    bound!(
        format!("JSON_ARRAY_APPEND(COALESCE({column}, JSON_ARRAY()), '$', JSON_EXTRACT("),
        json_text(&document(element)),
        ", '$'))"
    )
}

/// Every element equal to the value goes, compared as JSON as `json_equals`
/// compares a document (`1`, `"1"` and `true` differ, an object's key order
/// does not, an array's order does), and the rest keep their order and types;
/// a NULL column stays NULL. `JSON_TABLE` reads a JSON null as SQL NULL on
/// MySQL, hence the extra test when null is what is removed.
///
/// `JSON_ARRAYAGG` leaves its order undefined, so the kept elements are put
/// in their original order explicitly: MariaDB's takes an `ORDER BY`, MySQL's
/// runs as a window over them in that order. MariaDB's also stops at
/// `group_concat_max_len`, which the TideORM MySQL driver raises.
fn array_remove(column: &str, element: &Value, mariadb: bool) -> BoundSql {
    let value = document(element);
    let equal = json_equals("tideorm_element.v", &value, false, mariadb);
    let null_guard = if value.is_null() {
        "tideorm_element.v IS NOT NULL AND "
    } else {
        ""
    };
    let kept = "JSON_ARRAYAGG(JSON_EXTRACT(tideorm_element.v, '$')";
    let (open, aggregate, close) = if mariadb {
        (
            "(SELECT COALESCE(",
            format!("{kept} ORDER BY tideorm_element.i), JSON_ARRAY())"),
            ")",
        )
    } else {
        (
            "COALESCE((SELECT ",
            format!(
                "{kept}) OVER (ORDER BY tideorm_element.i \
                 ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)"
            ),
            " LIMIT 1), JSON_ARRAY())",
        )
    };
    bound!(
        format!(
            "CASE WHEN {column} IS NULL THEN NULL WHEN JSON_TYPE({column}) <> 'ARRAY' THEN {column} \
             ELSE {open}{aggregate} \
             FROM JSON_TABLE({column}, '$[*]' COLUMNS (i FOR ORDINALITY, v JSON PATH '$')) AS tideorm_element \
             WHERE {null_guard}NOT COALESCE("
        ),
        equal,
        format!(", FALSE){close} END")
    )
}

/// `JSON_SET` reads an index step of a non-array as the value itself, so
/// `$.k[1]` on a scalar wraps it in an array and `$.k[0]` replaces it; each
/// step's parent is checked to be the object or array the step needs first.
fn json_set(column: &str, path: &[JsonPathStep], value: &serde_json::Value) -> BoundSql {
    if path.is_empty() {
        return BoundSql::sql(column);
    }
    let guards = path.iter().enumerate().map(|(index, step)| {
        let kind = match step {
            JsonPathStep::Member(_) => Kind::Object,
            JsonPathStep::Element(_) => Kind::Array,
        };
        json::guard_sql(column, kind, json_path_text(&path[..index]))
    });
    bound!(
        "CASE WHEN ",
        BoundSql::join(guards, " AND "),
        format!(" THEN JSON_SET({column}, "),
        Value::String(Some(json_path_text(path))),
        ", JSON_EXTRACT(",
        json_text(value),
        format!(", '$')) ELSE {column} END")
    )
}

/// MariaDB's `LAG` and `LEAD` take no default. The same window finds no row
/// for a constant exactly where the default applies, where a `COALESCE` would
/// also replace a NULL value.
fn window_default(function: &str, column: &str, offset: &str, default: &str, over: &str) -> String {
    format!(
        "CASE WHEN {function}(1, {offset}) OVER ({over}) IS NULL THEN {default} \
         ELSE {function}({column}, {offset}) OVER ({over}) END"
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/mysql_dialect_tests.rs"]
mod tests;
