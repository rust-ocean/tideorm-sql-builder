use super::*;
use crate::*;

const BACKENDS: [&dyn SqlDialect; 4] = [
    &PostgresQueryBuilder,
    &MysqlQueryBuilder,
    &MariaDbDialect,
    &SqliteQueryBuilder,
];

fn bucket(dialect: &dyn SqlDialect, input: BucketInput, unit: DateUnit, zone: &str) -> String {
    let zone = BucketZone::parse(zone).unwrap();
    let bound = dialect
        .date_bucket(BoundSql::sql("at"), input, unit, &zone)
        .unwrap();
    bound.build(dialect).0
}

#[test]
fn a_zone_is_utc_an_offset_or_an_area_and_location() {
    for (zone, minutes) in [
        ("UTC", 0),
        ("+00:00", 0),
        ("-00:00", 0),
        ("+03:00", 180),
        ("-05:30", -330),
        ("+14:00", 840),
        ("-14:00", -840),
    ] {
        assert_eq!(BucketZone::parse(zone), Some(BucketZone::Offset(minutes)));
    }
    for name in [
        "Asia/Riyadh",
        "America/Argentina/Buenos_Aires",
        "America/Port-au-Prince",
        "Etc/GMT+3",
        "Etc/GMT-14",
    ] {
        assert_eq!(
            BucketZone::parse(name),
            Some(BucketZone::Named(name.to_string()))
        );
    }
    for refused in [
        "",
        "EST",
        "utc",
        "Z",
        "+3:00",
        "+0300",
        "03:00",
        "+14:01",
        "+15:00",
        "+03:60",
        "+0a:00",
        "Asia/",
        "/Riyadh",
        "Asia/Riyadh+3",
        "Asia/Riyadh-3",
        "Etc/GMT+",
        "Etc/GMT+123",
        "Asia/Riyadh' OR '1'='1",
        "Asia/Riyadh\\",
        "Asia/ Riyadh",
        "Asia/Riyadh\n",
        "Asia/Riyādh",
    ] {
        assert_eq!(BucketZone::parse(refused), None, "{refused:?}");
    }
}

/// PostgreSQL reads `AT TIME ZONE '+03:00'` as three hours west, so an offset
/// is added to the UTC clock instead.
#[test]
fn postgres_truncates_the_local_clock() {
    let postgres = |input, unit, zone| bucket(&PostgresQueryBuilder, input, unit, zone);
    assert_eq!(
        postgres(BucketInput::Zoned, DateUnit::Day, "+03:00"),
        "CAST(date_trunc('day', ((at AT TIME ZONE 'UTC') + INTERVAL '180 minutes')) AS DATE)"
    );
    assert_eq!(
        postgres(BucketInput::Zoned, DateUnit::Month, "UTC"),
        "CAST(date_trunc('month', (at AT TIME ZONE 'UTC')) AS DATE)"
    );
    assert_eq!(
        postgres(BucketInput::Utc, DateUnit::Year, "-05:30"),
        "CAST(date_trunc('year', (at + INTERVAL '-330 minutes')) AS DATE)"
    );
    assert_eq!(
        postgres(BucketInput::Zoned, DateUnit::Day, "Asia/Riyadh"),
        "CAST(date_trunc('day', (at AT TIME ZONE 'Asia/Riyadh')) AS DATE)"
    );
    assert_eq!(
        postgres(BucketInput::Utc, DateUnit::Day, "Asia/Riyadh"),
        "CAST(date_trunc('day', ((at AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Riyadh')) AS DATE)"
    );
}

#[test]
fn the_mysql_family_shifts_the_utc_clock_and_probes_its_named_zones() {
    for dialect in [&MysqlQueryBuilder as &dyn SqlDialect, &MariaDbDialect] {
        assert_eq!(
            bucket(dialect, BucketInput::Zoned, DateUnit::Day, "+03:00"),
            "CAST(DATE_FORMAT((at + INTERVAL 180 MINUTE), '%Y-%m-%d') AS DATE)"
        );
        assert_eq!(
            bucket(dialect, BucketInput::Utc, DateUnit::Month, "UTC"),
            "CAST(DATE_FORMAT(at, '%Y-%m-01') AS DATE)"
        );
        let named = bucket(dialect, BucketInput::Zoned, DateUnit::Year, "Asia/Riyadh");
        assert_eq!(
            named,
            "CAST(DATE_FORMAT(CONVERT_TZ(at, '+00:00', 'Asia/Riyadh'), '%Y-01-01') AS DATE)"
        );
        assert_eq!(
            dialect.zone_probes(&format!("SELECT {named}, {named}")),
            [(
                "Asia/Riyadh".to_string(),
                "SELECT CONVERT_TZ('2000-01-01 00:00:00', '+00:00', 'Asia/Riyadh') IS NOT NULL AS known \
                 FROM information_schema.schemata LIMIT 1"
                    .to_string()
            )]
        );
        assert!(dialect.zone_probes("SELECT 1").is_empty());
    }
    assert!(
        PostgresQueryBuilder
            .zone_probes("SELECT CONVERT_TZ(at, '+00:00', 'Asia/Riyadh')")
            .is_empty()
    );
}

#[test]
fn sqlite_takes_offsets_and_refuses_names() {
    let sqlite = |input, unit, zone| bucket(&SqliteQueryBuilder, input, unit, zone);
    assert_eq!(sqlite(BucketInput::Zoned, DateUnit::Day, "UTC"), "date(at)");
    assert_eq!(
        sqlite(BucketInput::Zoned, DateUnit::Month, "+03:00"),
        "date(at, '+180 minutes', 'start of month')"
    );
    assert_eq!(
        sqlite(BucketInput::Utc, DateUnit::Year, "-05:30"),
        "date(at, '-330 minutes', 'start of year')"
    );
    let named = BucketZone::Named("Asia/Riyadh".into());
    let refused = SqliteQueryBuilder
        .date_bucket(
            BoundSql::sql("at"),
            BucketInput::Zoned,
            DateUnit::Day,
            &named,
        )
        .unwrap_err();
    assert!(refused.to_string().contains("'+03:00'"), "{refused}");
}

#[test]
fn a_date_is_never_shifted() {
    for dialect in BACKENDS {
        let bare = bucket(dialect, BucketInput::Date, DateUnit::Month, "UTC");
        for zone in ["+14:00", "-14:00", "Asia/Riyadh"] {
            assert_eq!(
                bucket(dialect, BucketInput::Date, DateUnit::Month, zone),
                bare
            );
        }
    }
}
