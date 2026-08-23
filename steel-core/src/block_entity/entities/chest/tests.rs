use std::io::Cursor;

use simdnbt::borrow::read_compound;
use steel_registry::{init_vanilla_registry, vanilla_blocks, vanilla_items};

use super::*;

fn test_chest() -> ChestBlockEntity {
    init_vanilla_registry();
    ChestBlockEntity::new(
        Weak::new(),
        BlockPos::new(1, 2, 3),
        vanilla_blocks::CHEST.default_state(),
    )
}

#[test]
fn set_item_limits_stack_to_vanilla_container_maximum() {
    let chest = test_chest();
    chest
        .container
        .lock()
        .set_item(0, ItemStack::with_count(&vanilla_items::STONE, 100));

    assert_eq!(chest.container.lock().get_item(0).count(), 64);
}

#[test]
fn a_chest_holds_one_vanilla_half_worth_of_slots() {
    let chest = test_chest();
    assert_eq!(chest.container.lock().get_container_size(), 27);
}

#[test]
fn pre_remove_empties_the_chest_without_shrinking_it() {
    let chest = test_chest();
    chest
        .container
        .lock()
        .set_item(0, ItemStack::new(&vanilla_items::STONE));

    chest.pre_remove_side_effects(
        BlockPos::new(1, 2, 3),
        vanilla_blocks::CHEST.default_state(),
    );

    let container = chest.container.lock();
    assert_eq!(container.items.len(), CHEST_SLOTS);
    assert!(container.items.iter().all(ItemStack::is_empty));
}

#[test]
fn a_saved_chest_comes_back_with_its_items() {
    let chest = test_chest();
    chest
        .container
        .lock()
        .set_item(5, ItemStack::with_count(&vanilla_items::DIAMOND, 12));

    let saved = chest.save_custom_only();
    let mut bytes = Vec::new();
    saved.write(&mut bytes);
    let mut cursor = Cursor::new(bytes.as_slice());
    let Ok(borrowed) = read_compound(&mut cursor) else {
        panic!("saved chest data should reborrow");
    };

    let loaded = test_chest();
    loaded.load_additional(&borrowed);

    let container = loaded.container.lock();
    assert_eq!(container.get_item(5).item(), &*vanilla_items::DIAMOND);
    assert_eq!(container.get_item(5).count(), 12);
    assert!(container.get_item(4).is_empty());
}

#[test]
fn a_trapped_chest_uses_its_own_block_entity_type() {
    init_vanilla_registry();
    let trapped = ChestBlockEntity::new_trapped(
        Weak::new(),
        BlockPos::new(1, 2, 3),
        vanilla_blocks::TRAPPED_CHEST.default_state(),
    );

    assert_eq!(
        trapped.base().block_entity_type().key,
        vanilla_block_entity_types::TRAPPED_CHEST.key
    );
}
