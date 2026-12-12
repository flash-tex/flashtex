//! A stored S₀ stands for a run on its own calendar day only (DESIGN.md
//! §13, 2026-11-01), and the day is the one its run took, not its clock
//! converted with the time zone of now (daniel-parent's MAJOR on #2038).
//! Its own test binary: it changes the process's `TZ`.

#[cfg(unix)]
#[test]
fn a_state_taken_in_another_time_zone_is_of_its_own_day() {
    use flashtex_engine::host::same_day;
    use flashtex_engine::pdftex::utils::calendar_day;
    extern "C" {
        fn tzset();
    }
    let zone = |tz: &str| {
        std::env::set_var("TZ", tz);
        // SAFETY: tzset only reads TZ; this binary's one test sets it.
        unsafe { tzset() };
    };
    if std::env::var("FORCE_SOURCE_DATE").as_deref() == Ok("1") {
        return; // the date may not come from the clock
    }
    // 2026-12-12 23:30 UTC: 2026-12-13 13:30 at UTC+14
    let taken = (1_797_118_200_i64, 0);
    let now = (taken.0 + 60, 0);
    zone("UTC0");
    let day = calendar_day(taken.0);
    assert!(day.is_some());
    // the same zone, a minute later: the same day
    assert!(same_day(day, now).is_ok());
    // the time zone moved to UTC+14: today is the 13th there, and the
    // state holds the 12th (its clock, converted at UTC+14, says the 13th)
    zone("<+14>-14");
    assert_ne!(calendar_day(now.0), day, "the zone changed the date");
    assert_eq!(calendar_day(taken.0), calendar_day(now.0));
    assert!(same_day(day, now).is_err());
}
