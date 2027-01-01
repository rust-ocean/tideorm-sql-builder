use jiff::{civil, tz::Offset};

/// [Postgresql reference](https://www.postgresql.org/docs/current/datatype-datetime.html#DATATYPE-DATETIME-INPUT-TIMES)
///
/// [Mysql reference](https://dev.mysql.com/doc/refman/8.4/en/fractional-seconds.html)
///
/// [Sqlite reference](https://sqlite.org/lang_datefunc.html)
#[test]

fn format_time_constant() {
    use crate::{MysqlQueryBuilder, PostgresQueryBuilder, SqliteQueryBuilder};

    let time = civil::time(1, 2, 3, 123_456_000).into();

    let mut string = String::new();
    macro_rules! compare {
        ($a:ident, $b:literal) => {
            super::values::prepare_constant(&PostgresQueryBuilder, &$a, &mut string).unwrap();
            assert_eq!(string, $b);

            string.clear();

            super::values::prepare_constant(&MysqlQueryBuilder, &$a, &mut string).unwrap();
            assert_eq!(string, $b);

            string.clear();

            super::values::prepare_constant(&SqliteQueryBuilder, &$a, &mut string).unwrap();
            assert_eq!(string, $b);

            string.clear();
        };
    }

    compare!(time, "'01:02:03.123456'");

    let dt = civil::date(2015, 6, 3).at(12, 34, 56, 123_456_000);

    let date_time = dt.into();

    compare!(date_time, "'2015-06-03 12:34:56.123456'");

    let timestamp = Offset::UTC.to_timestamp(dt).unwrap().into();

    compare!(timestamp, "'2015-06-03 12:34:56.123456 +00:00'");

    // the digits past a microsecond are cut, never rounded up
    let time = civil::time(23, 59, 59, 999_999_999).into();

    compare!(time, "'23:59:59.999999'");
}

#[test]
fn prepare_type_ref_escape_array() {
    use crate::{PostgresQueryBuilder, TypeRef};

    let mut buf = String::new();
    let test_cases = [
        ("text", r#""text""#),
        ("text[]", r#""text"[]"#),
        ("text[][]", r#""text"[][]"#),
        ("text[][][]", r#""text"[][][]"#),
        ("text[][][][]", r#""text"[][][][]"#),
        ("text[][][][][]", r#""text"[][][][][]"#),
    ];
    for (ty, expect) in test_cases {
        super::functions::prepare_type_ref(&PostgresQueryBuilder, &TypeRef::from(ty), &mut buf);
        assert_eq!(buf, expect);
        buf.clear();
    }
}

#[test]
fn prepare_array_null_and_empty() {
    use crate::{ArrayType, PostgresQueryBuilder, QueryBuilder, Value};

    let mut string = String::new();
    PostgresQueryBuilder
        .prepare_value(Value::Array(ArrayType::String, None), &mut string)
        .unwrap();
    assert_eq!(string, "NULL");

    string.clear();
    PostgresQueryBuilder
        .prepare_value(Vec::<String>::new().into(), &mut string)
        .unwrap();
    assert_eq!(string, "'{}'");
}
