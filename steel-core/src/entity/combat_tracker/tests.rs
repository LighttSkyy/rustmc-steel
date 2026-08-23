use steel_registry::{init_vanilla_registry, vanilla_damage_types};

use super::*;

/// A hit with no fall context at all.
fn plain(tick_count: i32) -> CombatContext {
    CombatContext {
        tick_count,
        alive: true,
        fall_distance: 0.0,
        fall_location: None,
        source_is_living: false,
    }
}

#[test]
fn a_hit_from_a_living_entity_starts_combat_once() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    let source = DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK);

    let first = tracker.record_damage(
        &source,
        4.0,
        CombatContext {
            source_is_living: true,
            ..plain(10)
        },
    );
    assert!(first.entered_combat, "the first blow opens the fight");

    let second = tracker.record_damage(
        &source,
        4.0,
        CombatContext {
            source_is_living: true,
            ..plain(20)
        },
    );
    assert!(!second.entered_combat, "the fight is already open");
    assert_eq!(tracker.entries().len(), 2);
    assert_eq!(tracker.combat_duration(30), 20);
}

#[test]
fn environmental_damage_does_not_open_a_fight() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    let source = DamageSource::environment(&vanilla_damage_types::CACTUS);

    let transition = tracker.record_damage(&source, 1.0, plain(5));
    assert_eq!(transition, CombatTransition::default());
    assert_eq!(tracker.entries().len(), 1);
}

#[test]
fn the_log_expires_after_a_hundred_quiet_ticks_out_of_combat() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::CACTUS),
        1.0,
        plain(0),
    );

    assert_eq!(
        tracker.recheck_status(100, true),
        CombatTransition::default()
    );
    assert_eq!(
        tracker.entries().len(),
        1,
        "100 ticks is still within reset"
    );

    assert_eq!(
        tracker.recheck_status(101, true),
        CombatTransition::default()
    );
    assert!(tracker.entries().is_empty(), "101 ticks clears the log");
}

#[test]
fn a_fight_holds_the_log_for_three_hundred_ticks_and_reports_leaving() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK),
        4.0,
        CombatContext {
            source_is_living: true,
            ..plain(0)
        },
    );

    assert_eq!(
        tracker.recheck_status(300, true),
        CombatTransition::default()
    );
    assert_eq!(tracker.entries().len(), 1);

    let transition = tracker.recheck_status(301, true);
    assert!(
        transition.left_combat,
        "the fight ends after 300 quiet ticks"
    );
    assert!(tracker.entries().is_empty());
}

#[test]
fn death_clears_the_log_immediately() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK),
        4.0,
        CombatContext {
            source_is_living: true,
            ..plain(0)
        },
    );

    let transition = tracker.recheck_status(1, false);
    assert!(transition.left_combat);
    assert!(tracker.entries().is_empty());
}

#[test]
fn a_fatal_fall_credits_the_hit_that_knocked_the_victim_off() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();

    // The shove that started the fall.
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK).with_causing_entity(7),
        2.0,
        CombatContext {
            source_is_living: true,
            ..plain(0)
        },
    );
    // The landing itself, ten blocks down.
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::FALL),
        7.0,
        CombatContext {
            fall_distance: 10.0,
            ..plain(20)
        },
    );

    let knock_off = tracker
        .most_significant_fall()
        .expect("a 10-block fall is significant");
    assert_eq!(knock_off.source.causing_entity_id, Some(7));
}

#[test]
fn a_short_fall_is_not_significant_enough_to_name() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK),
        2.0,
        CombatContext {
            source_is_living: true,
            ..plain(0)
        },
    );
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::FALL),
        1.0,
        CombatContext {
            fall_distance: 4.0,
            ..plain(20)
        },
    );

    assert!(tracker.most_significant_fall().is_none());
}

#[test]
fn a_big_hit_while_climbing_names_the_climbable() {
    init_vanilla_registry();
    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK),
        6.0,
        CombatContext {
            fall_location: Some(FallLocation::Ladder),
            source_is_living: true,
            ..plain(0)
        },
    );

    let entry = tracker
        .most_significant_fall()
        .expect("6 damage on a ladder beats the 5.0 threshold");
    assert_eq!(entry.fall_location, Some(FallLocation::Ladder));
}

#[test]
fn fall_locations_use_the_vanilla_translation_keys() {
    assert_eq!(
        FallLocation::Water.language_key(),
        "death.fell.accident.water"
    );
    assert_eq!(
        FallLocation::TwistingVines.language_key(),
        "death.fell.accident.twisting_vines"
    );
}
