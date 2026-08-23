use std::io::Cursor;

use simdnbt::borrow::read_compound;
use steel_registry::{init_vanilla_registry, vanilla_blocks, vanilla_items};

use super::*;

fn test_furnace() -> FurnaceBlockEntity {
    init_vanilla_registry();
    FurnaceBlockEntity::new(
        Weak::new(),
        BlockPos::new(1, 2, 3),
        vanilla_blocks::FURNACE.default_state(),
    )
}

#[test]
fn an_unlit_furnace_with_fuel_and_input_lights_itself() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::with_count(&vanilla_items::COAL, 2));
    }

    let (was_lit, is_lit, changed) = furnace.container.lock().tick();

    assert!(!was_lit);
    assert!(is_lit);
    assert!(changed);
    let container = furnace.container.lock();
    // One coal burns for eight items and leaves the stack one shorter.
    assert_eq!(container.lit_total_time(), 1600);
    assert_eq!(container.get_item(SLOT_FUEL).count(), 1);
    assert_eq!(container.cooking_timer(), 1);
    assert_eq!(container.cooking_total_time(), 200);
}

#[test]
fn smelting_finishes_after_the_recipe_time() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(
            SLOT_INPUT,
            ItemStack::with_count(&vanilla_items::RAW_IRON, 2),
        );
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }

    for _ in 0..200 {
        furnace.container.lock().tick();
    }

    let container = furnace.container.lock();
    assert!(
        container
            .get_item(SLOT_RESULT)
            .is(&vanilla_items::IRON_INGOT)
    );
    assert_eq!(container.get_item(SLOT_RESULT).count(), 1);
    assert_eq!(container.get_item(SLOT_INPUT).count(), 1);
    assert_eq!(container.recipes_used.len(), 1);
}

#[test]
fn a_lava_bucket_leaves_an_empty_bucket_behind() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::LAVA_BUCKET));
    }

    furnace.container.lock().tick();

    let container = furnace.container.lock();
    assert!(container.get_item(SLOT_FUEL).is(&vanilla_items::BUCKET));
    assert_eq!(container.lit_total_time(), 20000);
}

#[test]
fn progress_cools_down_twice_as_fast_as_it_builds() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }

    for _ in 0..10 {
        furnace.container.lock().tick();
    }
    // Taking the fuel out mid-cook leaves the fire lit, so empty the fire too.
    {
        let mut container = furnace.container.lock();
        assert_eq!(container.cooking_timer(), 10);
        container.lit_time_remaining = 0;
        container.set_item(SLOT_FUEL, ItemStack::empty());
    }

    furnace.container.lock().tick();
    assert_eq!(furnace.container.lock().cooking_timer(), 8);
}

#[test]
fn a_full_result_slot_stops_the_furnace() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
        container.set_item(
            SLOT_RESULT,
            ItemStack::with_count(&vanilla_items::IRON_INGOT, 64),
        );
    }

    let (_, is_lit, _) = furnace.container.lock().tick();

    assert!(!is_lit, "nothing should burn while the result slot is full");
    assert_eq!(furnace.container.lock().cooking_timer(), 0);
}

#[test]
fn swapping_the_input_restarts_the_progress() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }

    for _ in 0..50 {
        furnace.container.lock().tick();
    }
    assert_eq!(furnace.container.lock().cooking_timer(), 50);

    furnace
        .container
        .lock()
        .set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_GOLD));

    assert_eq!(furnace.container.lock().cooking_timer(), 0);
}

#[test]
fn only_fuel_and_one_bucket_go_into_the_fuel_slot() {
    let furnace = test_furnace();
    let container = furnace.container.lock();

    assert!(container.can_place_item(SLOT_FUEL, &ItemStack::new(&vanilla_items::COAL)));
    assert!(container.can_place_item(SLOT_FUEL, &ItemStack::new(&vanilla_items::BUCKET)));
    assert!(!container.can_place_item(SLOT_FUEL, &ItemStack::new(&vanilla_items::IRON_INGOT)));
    assert!(!container.can_place_item(SLOT_RESULT, &ItemStack::new(&vanilla_items::COAL)));
    assert!(container.can_place_item(SLOT_INPUT, &ItemStack::new(&vanilla_items::IRON_INGOT)));
}

#[test]
fn a_saved_furnace_comes_back_with_its_items_and_timers() {
    let furnace = test_furnace();
    {
        let mut container = furnace.container.lock();
        container.set_item(
            SLOT_INPUT,
            ItemStack::with_count(&vanilla_items::RAW_IRON, 5),
        );
        container.set_item(SLOT_FUEL, ItemStack::with_count(&vanilla_items::COAL, 3));
        container.set_item(
            SLOT_RESULT,
            ItemStack::with_count(&vanilla_items::IRON_INGOT, 2),
        );
    }
    for _ in 0..250 {
        furnace.container.lock().tick();
    }

    let saved = furnace.save_custom_only();
    let mut bytes = Vec::new();
    saved.write(&mut bytes);
    let mut cursor = Cursor::new(bytes.as_slice());
    let Ok(borrowed) = read_compound(&mut cursor) else {
        panic!("saved furnace data should reborrow");
    };

    let resumed = test_furnace();
    resumed.load_additional(&borrowed);

    let (before, after) = (furnace.container.lock(), resumed.container.lock());
    assert_eq!(
        after.get_item(SLOT_INPUT).count(),
        before.get_item(SLOT_INPUT).count()
    );
    assert_eq!(
        after.get_item(SLOT_FUEL).count(),
        before.get_item(SLOT_FUEL).count()
    );
    assert_eq!(
        after.get_item(SLOT_RESULT).count(),
        before.get_item(SLOT_RESULT).count()
    );
    assert_eq!(after.lit_time_remaining(), before.lit_time_remaining());
    assert_eq!(after.lit_total_time(), before.lit_total_time());
    assert_eq!(after.cooking_timer(), before.cooking_timer());
    assert_eq!(after.cooking_total_time(), before.cooking_total_time());
    // The experience owed for what was already smelted survives a reload too.
    assert_eq!(after.recipes_used.len(), before.recipes_used.len());
    assert_eq!(after.recipes_used[0].1, before.recipes_used[0].1);
}
