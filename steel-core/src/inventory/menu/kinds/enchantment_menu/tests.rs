use std::sync::Arc;

use glam::DVec3;
use steel_registry::{
    data_components::components::ItemEnchantments, init_vanilla_registry, item_stack::ItemStack,
    vanilla_blocks, vanilla_items,
};
use steel_utils::{
    BlockPos, ChunkPos, Downcast as _,
    types::{GameType, UpdateFlags},
};

use super::{EnchantmentKind, OFFER_COUNT, bookshelf_offsets, enchantment};
use crate::{
    behavior::init_behaviors,
    entity::Entity as _,
    inventory::{click::Click, container::Container as _, menu::Menu},
    player::Player,
    test_support::{TestPlayerBuilder, fresh_test_world, insert_ready_full_chunk},
    world::World,
};

/// Menu slot of the first hotbar slot: two table slots plus the main inventory.
const FIRST_HOTBAR_SLOT: usize = 29;

fn test_table(key: &'static str) -> (Arc<World>, Arc<Player>, BlockPos, Menu) {
    init_vanilla_registry();
    init_behaviors();
    let world = fresh_test_world(key);
    // Centred inside one chunk so the whole bookshelf ring is loaded.
    let pos = BlockPos::new(8, 64, 8);
    insert_ready_full_chunk(&world, ChunkPos::from_block_pos(pos));
    assert!(world.set_block(
        pos,
        vanilla_blocks::ENCHANTING_TABLE.default_state(),
        UpdateFlags::UPDATE_ALL,
    ));
    let player = TestPlayerBuilder::new(Arc::clone(&world), "EnchantTester", 1).build();
    player.restore_game_modes(GameType::Survival, None);
    player.base().set_position_local(DVec3::new(8.5, 64.0, 8.5));
    let seed = player.enchantment_seed();
    let menu = enchantment(Arc::clone(&player.inventory), 1, pos, &world, seed);
    (world, player, pos, menu)
}

/// Shift-clicks `stack` from the hotbar into the table.
fn insert_from_hotbar(menu: &mut Menu, player: &Player, hotbar_slot: usize, stack: ItemStack) {
    player.inventory.lock().set_item(hotbar_slot, stack);
    menu.clicked(
        Click::QuickMove {
            slot: FIRST_HOTBAR_SLOT + hotbar_slot,
        },
        player,
    );
}

/// Surrounds the table with a full ring of bookshelves.
fn build_bookshelf_ring(world: &Arc<World>, pos: BlockPos) {
    for (x, y, z) in bookshelf_offsets() {
        assert!(world.set_block(
            pos.offset(x, y, z),
            vanilla_blocks::BOOKSHELF.default_state(),
            UpdateFlags::UPDATE_ALL,
        ));
    }
}

fn offer_costs(menu: &Menu) -> [i32; OFFER_COUNT] {
    let Some(kind) = menu.kind().downcast_ref::<EnchantmentKind>() else {
        panic!("the enchantment builder should create an enchantment menu");
    };
    kind.offer_costs
}

fn table_item(menu: &Menu) -> ItemStack {
    let Some(kind) = menu.kind().downcast_ref::<EnchantmentKind>() else {
        panic!("the enchantment builder should create an enchantment menu");
    };
    kind.enchant_container.lock().get_item(0).clone()
}

#[test]
fn the_ring_is_two_layers_of_sixteen_positions() {
    // Vanilla's offsets are the 5x5 perimeter at the table's own height and one
    // block above it.
    assert_eq!(bookshelf_offsets().count(), 32);
    assert!(bookshelf_offsets().all(|(x, _, z)| x.abs() == 2 || z.abs() == 2));
}

#[test]
fn an_unenchantable_item_offers_nothing() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_unenchantable");
    build_bookshelf_ring(&world, pos);

    insert_from_hotbar(&mut menu, &player, 0, ItemStack::new(&vanilla_items::STONE));

    assert_eq!(offer_costs(&menu), [0; OFFER_COUNT]);
}

#[test]
fn a_full_ring_offers_thirty_levels() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_full_ring");
    build_bookshelf_ring(&world, pos);

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );

    // The last offer is floored at twice the (capped) bookshelf count.
    assert_eq!(offer_costs(&menu)[2], 30);

    let Some(kind) = menu.kind().downcast_ref::<EnchantmentKind>() else {
        panic!("the enchantment builder should create an enchantment menu");
    };
    assert_ne!(kind.level_clue[2].get(menu.behavior()), -1);
    assert_ne!(kind.enchantment_clue[2].get(menu.behavior()), -1);
}

#[test]
fn bookshelves_behind_a_wall_do_not_count() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_blocked_ring");
    build_bookshelf_ring(&world, pos);

    // Vanilla only counts a shelf when the block between it and the table lets
    // the power through, so walling the table in cuts it off entirely.
    for (x, y, z) in bookshelf_offsets() {
        // Neighbouring shelves share a blocking position, so this walls the
        // table in with fewer blocks than there are offsets.
        world.set_block(
            pos.offset(x / 2, y, z / 2),
            vanilla_blocks::STONE.default_state(),
            UpdateFlags::UPDATE_ALL,
        );
    }

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );

    // Without power the roll is `random.nextInt(8) + 1`, so it can never reach
    // the levels a full ring offers.
    assert!(offer_costs(&menu)[2] <= 8, "{:?}", offer_costs(&menu));
}

#[test]
fn enchanting_charges_levels_and_lapis_and_rerolls_the_seed() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_enchant");
    build_bookshelf_ring(&world, pos);
    player.experience.lock().set_levels(30);
    let seed_before = player.enchantment_seed();

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );
    insert_from_hotbar(
        &mut menu,
        &player,
        1,
        ItemStack::new(&vanilla_items::LAPIS_LAZULI).copy_with_count(64),
    );

    assert!(menu.click_menu_button(2, &player));

    let enchanted = table_item(&menu);
    let Some(enchantments) = enchanted.get_enchantments() else {
        panic!("the third offer should always apply at least one enchantment");
    };
    assert!(!enchantments.is_empty());

    // The third offer requires thirty levels but only charges three of them.
    assert_eq!(player.experience.lock().level(), 27);
    let Some(kind) = menu.kind().downcast_ref::<EnchantmentKind>() else {
        panic!("the enchantment builder should create an enchantment menu");
    };
    assert_eq!(kind.enchant_container.lock().get_item(1).count(), 61);
    assert_ne!(player.enchantment_seed(), seed_before);
    assert_eq!(kind.seed, player.enchantment_seed());
}

#[test]
fn enchanting_is_refused_without_lapis() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_no_lapis");
    build_bookshelf_ring(&world, pos);
    player.experience.lock().set_levels(30);

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );

    assert!(!menu.click_menu_button(2, &player));
    assert!(
        table_item(&menu)
            .get_enchantments()
            .is_none_or(ItemEnchantments::is_empty)
    );
    assert_eq!(player.experience.lock().level(), 30);
}

#[test]
fn enchanting_is_refused_without_levels() {
    let (world, player, pos, mut menu) = test_table("enchantment_menu_no_levels");
    build_bookshelf_ring(&world, pos);
    player.experience.lock().set_levels(3);

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );
    insert_from_hotbar(
        &mut menu,
        &player,
        1,
        ItemStack::new(&vanilla_items::LAPIS_LAZULI).copy_with_count(64),
    );

    // Three levels covers the button's own cost but not the thirty the offer
    // demands.
    assert!(!menu.click_menu_button(2, &player));
    assert_eq!(player.experience.lock().level(), 3);
}

#[test]
fn only_one_item_shift_clicks_into_the_table() {
    let (_world, player, _pos, mut menu) = test_table("enchantment_menu_single_item");

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::BOOK).copy_with_count(16),
    );

    assert_eq!(table_item(&menu).count(), 1);
    assert_eq!(player.inventory.lock().get_item(0).count(), 15);
}

#[test]
fn lapis_shift_clicks_into_the_payment_slot() {
    let (_world, player, _pos, mut menu) = test_table("enchantment_menu_lapis_routing");

    insert_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::LAPIS_LAZULI).copy_with_count(5),
    );

    let Some(kind) = menu.kind().downcast_ref::<EnchantmentKind>() else {
        panic!("the enchantment builder should create an enchantment menu");
    };
    let container = kind.enchant_container.lock();
    assert!(container.get_item(0).is_empty());
    assert_eq!(container.get_item(1).count(), 5);
}

#[test]
fn validity_requires_the_table_and_interaction_range() {
    let (world, player, pos, menu) = test_table("enchantment_menu_validity");
    assert!(menu.still_valid(&player));

    player
        .base()
        .set_position_local(DVec3::new(28.0, 64.0, 8.5));
    assert!(!menu.still_valid(&player));

    player.base().set_position_local(DVec3::new(8.5, 64.0, 8.5));
    assert!(world.set_block(
        pos,
        vanilla_blocks::AIR.default_state(),
        UpdateFlags::UPDATE_ALL,
    ));
    assert!(!menu.still_valid(&player));
}
