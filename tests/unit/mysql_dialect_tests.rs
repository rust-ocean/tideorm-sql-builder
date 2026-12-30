use super::*;

fn texts(texts: &[&str]) -> Vec<Value> {
    texts
        .iter()
        .map(|text| Value::String(Some(text.to_string())))
        .collect()
}

/// `JSON_SET` would wrap a scalar parent of an index step in an array, or
/// replace it, so each step's parent is checked first and a wrong one leaves
/// the column as it is.
#[test]
fn json_set_checks_each_parent_first() {
    let path = [JsonPathStep::Member("k".into()), JsonPathStep::Element(1)];
    for dialect in [&MysqlQueryBuilder as &dyn SqlDialect, &MariaDbDialect] {
        let (sql, values) = dialect
            .json_set("`doc`", &path, &serde_json::json!(5))
            .build(dialect);
        assert_eq!(
            sql,
            "CASE WHEN JSON_TYPE(JSON_EXTRACT(`doc`, ?)) = 'OBJECT' \
             AND JSON_TYPE(JSON_EXTRACT(`doc`, ?)) = 'ARRAY' \
             THEN JSON_SET(`doc`, ?, JSON_EXTRACT(?, '$')) ELSE `doc` END"
        );
        assert_eq!(values, texts(&["$", r#"$."k""#, r#"$."k"[1]"#, "5"]));

        let (sql, values) = dialect
            .json_set("`doc`", &[], &serde_json::json!(5))
            .build(dialect);
        assert_eq!((sql.as_str(), values.len()), ("`doc`", 0));
    }
}

/// `JSON_ARRAYAGG` leaves its order undefined, so the kept elements are put
/// in their original order explicitly: an `ORDER BY` in MariaDB's, a window
/// in that order for MySQL's.
#[test]
fn array_remove_keeps_the_original_order() {
    let render = |dialect: &dyn SqlDialect| {
        dialect
            .array_remove("`doc`", "", Value::from("B"))
            .build(dialect)
            .0
    };
    assert_eq!(
        render(&MysqlQueryBuilder),
        "CASE WHEN `doc` IS NULL THEN NULL WHEN JSON_TYPE(`doc`) <> 'ARRAY' THEN `doc` \
         ELSE COALESCE((SELECT JSON_ARRAYAGG(JSON_EXTRACT(tideorm_element.v, '$')) \
         OVER (ORDER BY tideorm_element.i ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) \
         FROM JSON_TABLE(`doc`, '$[*]' COLUMNS (i FOR ORDINALITY, v JSON PATH '$')) AS tideorm_element \
         WHERE NOT COALESCE(tideorm_element.v = CAST(? AS JSON), FALSE) LIMIT 1), JSON_ARRAY()) END"
    );
    assert_eq!(
        render(&MariaDbDialect),
        "CASE WHEN `doc` IS NULL THEN NULL WHEN JSON_TYPE(`doc`) <> 'ARRAY' THEN `doc` \
         ELSE (SELECT COALESCE(JSON_ARRAYAGG(JSON_EXTRACT(tideorm_element.v, '$') \
         ORDER BY tideorm_element.i), JSON_ARRAY()) \
         FROM JSON_TABLE(`doc`, '$[*]' COLUMNS (i FOR ORDINALITY, v JSON PATH '$')) AS tideorm_element \
         WHERE NOT COALESCE((CASE WHEN tideorm_element.v IS NOT NULL \
         THEN JSON_EQUALS(tideorm_element.v, ?) END), FALSE)) END"
    );
}

/// `JSON_CONTAINS` takes `{"a": 1}` for a part of `{"a": 1, "b": 2}`, so an
/// element is compared whole.
#[test]
fn array_predicates_compare_whole_elements() {
    let render = |dialect: &dyn SqlDialect, operator, element: serde_json::Value| {
        dialect
            .array_predicate("`doc`", operator, vec![Value::from(element)], false)
            .build(dialect)
            .0
    };
    let object = serde_json::json!({"a": 1});
    assert_eq!(
        render(&MysqlQueryBuilder, ArrayOperator::Contains, object.clone()),
        "(JSON_TYPE(`doc`) = 'ARRAY' AND (CAST(? AS JSON) MEMBER OF(`doc`)))"
    );
    assert_eq!(
        render(&MariaDbDialect, ArrayOperator::Contains, object.clone()),
        "(JSON_TYPE(`doc`) = 'ARRAY' AND (EXISTS (SELECT 1 FROM \
         JSON_TABLE(`doc`, '$[*]' COLUMNS (v JSON PATH '$')) AS tideorm_element \
         WHERE (CASE WHEN tideorm_element.v IS NOT NULL \
         THEN JSON_EQUALS(tideorm_element.v, ?) END))))"
    );
    assert_eq!(
        render(&MariaDbDialect, ArrayOperator::Contains, 1.into()),
        "(JSON_TYPE(`doc`) = 'ARRAY' AND (JSON_CONTAINS(`doc`, ?)))"
    );
    assert_eq!(
        render(&MysqlQueryBuilder, ArrayOperator::ContainedBy, object),
        "(JSON_TYPE(`doc`) = 'ARRAY' AND (NOT EXISTS (SELECT 1 FROM \
         JSON_TABLE(`doc`, '$[*]' COLUMNS (v JSON PATH '$')) AS tideorm_element \
         WHERE NOT COALESCE(tideorm_element.v = CAST(? AS JSON), FALSE))))"
    );
}

#[test]
fn ignoring_case_lowers_both_sides() {
    for dialect in [&MysqlQueryBuilder as &dyn SqlDialect, &MariaDbDialect] {
        let (sql, values) = dialect
            .literal_match_ignoring_case("`name`", "A%", false, true)
            .unwrap()
            .build(dialect);
        assert_eq!(sql, "LOWER(`name`) LIKE LOWER(?) ESCAPE '!'");
        assert_eq!(values, texts(&["A!%%"]));
    }
}
