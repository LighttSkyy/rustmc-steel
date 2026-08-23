use std::sync::Arc;

use glam::DVec3;
use steel_registry::blocks::block_state_ext::BlockStateExt as _;
use steel_registry::blocks::properties::BlockStateProperties;
use steel_registry::{init_vanilla_registry, item_stack::ItemStack, vanilla_blocks, vanilla_items};
use steel_utils::{
    BlockPos, ChunkPos, Downcast as _,
    locks::SyncMutex,
    types::{GameType, UpdateFlags},
};

use super::{DATA_COUNT, FurnaceKind, furnace};
use crate::{
    behavior::init_behaviors,
    block_entity::{
        SharedBlockEntity,
        entities::{FurnaceBlockEntity, FurnaceContainer, SLOT_FUEL, SLOT_INPUT, SLOT_RESULT},
        init_block_entities,
    },
    entity::Entity as _,
    inventory::{click::Click, container::Container as _, lock::ContainerRef, menu::Menu},
    player::Player,
    test_support::{TestPlayerBuilder, fresh_test_world, insert_ready_full_chunk},
    world::World,
};

/// Menu slot of the first hotbar slot: three furnace slots plus the main inventory.
const FIRST_HOTBAR_SLOT: usize = 30;

fn test_furnace(key: &'static str) -> (Arc<World>, Arc<Player>, BlockPos, Menu) {
    init_vanilla_registry();
    init_behaviors();
    init_block_entities();
    let world = fresh_test_world(key);
    let pos = BlockPos::new(8, 64, 8);
    insert_ready_full_chunk(&world, ChunkPos::from_block_pos(pos));
    assert!(world.set_block(
        pos,
        vanilla_blocks::FURNACE.default_state(),
        UpdateFlags::UPDATE_ALL,
    ));

    let player = TestPlayerBuilder::new(Arc::clone(&world), "FurnaceTester", 1).build();
    player.restore_game_modes(GameType::Survival, None);
    player.base().set_position_local(DVec3::new(8.5, 64.0, 8.5));

    let Some(block_entity) = world.get_block_entity(pos) else {
        panic!("placing a furnace should create its block entity");
    };
    let Some(container_ref) = ContainerRef::from_block_entity(block_entity) else {
        panic!("a furnace block entity should expose its container");
    };

    let menu = furnace(Arc::clone(&player.inventory), 1, container_ref, pos, &world);
    (world, player, pos, menu)
}

fn furnace_entity(world: &World, pos: BlockPos) -> SharedBlockEntity {
    let Some(block_entity) = world.get_block_entity(pos) else {
        panic!("the furnace block entity should still be there");
    };
    block_entity
}

fn furnace_container(block_entity: &SharedBlockEntity) -> Arc<SyncMutex<FurnaceContainer>> {
    let Some(furnace) = block_entity.downcast_ref::<FurnaceBlockEntity>() else {
        panic!("the block entity at a furnace should be a furnace");
    };
    furnace.container()
}

/// Shift-clicks the stack in `hotbar_slot` and returns where it ended up.
fn shift_click_from_hotbar(menu: &mut Menu, player: &Player, hotbar_slot: usize, stack: ItemStack) {
    player.inventory.lock().set_item(hotbar_slot, stack);
    menu.clicked(
        Click::QuickMove {
            slot: FIRST_HOTBAR_SLOT + hotbar_slot,
        },
        player,
    );
}

#[test]
fn fuel_and_smeltable_items_shift_click_into_their_own_slots() {
    let (world, player, pos, mut menu) = test_furnace("furnace_menu_shift_click");
    let furnace = furnace_entity(&world, pos);

    shift_click_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::with_count(&vanilla_items::COAL, 8),
    );
    shift_click_from_hotbar(
        &mut menu,
        &player,
        1,
        ItemStack::with_count(&vanilla_items::RAW_IRON, 3),
    );

    let container = furnace_container(&furnace);
    let container = container.lock();
    assert_eq!(container.get_item(SLOT_FUEL).count(), 8);
    assert!(container.get_item(SLOT_FUEL).is(&vanilla_items::COAL));
    assert_eq!(container.get_item(SLOT_INPUT).count(), 3);
    assert!(container.get_item(SLOT_INPUT).is(&vanilla_items::RAW_IRON));
}

#[test]
fn an_item_that_is_neither_fuel_nor_smeltable_stays_in_the_inventory() {
    let (world, player, pos, mut menu) = test_furnace("furnace_menu_unrelated_item");
    let furnace = furnace_entity(&world, pos);

    shift_click_from_hotbar(
        &mut menu,
        &player,
        0,
        ItemStack::new(&vanilla_items::DIAMOND_SWORD),
    );

    let container = furnace_container(&furnace);
    let container = container.lock();
    assert!(container.get_item(SLOT_FUEL).is_empty());
    assert!(container.get_item(SLOT_INPUT).is_empty());
    // Vanilla sends it to the main inventory instead.
    assert!(player.inventory.lock().get_item(0).is_empty());
}

#[test]
fn the_progress_values_reach_the_client_as_data_slots() {
    let (world, player, pos, mut menu) = test_furnace("furnace_menu_progress");
    let furnace = furnace_entity(&world, pos);
    {
        let container = furnace_container(&furnace);
        let mut container = container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }

    furnace.tick(&world);
    menu.on_tick(&player);

    let Some(kind) = menu.kind().downcast_ref::<FurnaceKind>() else {
        panic!("the furnace builder should create a furnace menu");
    };
    let data = kind.data.map(|slot| slot.get(menu.behavior()));
    assert_eq!(data.len(), DATA_COUNT);
    // The tick that lights the fire sets the full burn time without spending
    // any of it, and cooking starts the same tick: one tick of the two hundred
    // an iron ingot needs.
    assert_eq!(data[0], 1600);
    assert_eq!(data[1], 1600);
    assert_eq!(data[2], 1);
    assert_eq!(data[3], 200);
}

#[test]
fn taking_the_result_pays_out_the_stored_experience() {
    let (world, player, pos, mut menu) = test_furnace("furnace_menu_experience");
    let furnace = furnace_entity(&world, pos);
    {
        let container = furnace_container(&furnace);
        let mut container = container.lock();
        container.set_item(
            SLOT_INPUT,
            ItemStack::with_count(&vanilla_items::RAW_IRON, 2),
        );
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }

    for _ in 0..200 {
        furnace.tick(&world);
    }
    {
        let container = furnace_container(&furnace);
        let container = container.lock();
        assert!(
            container
                .get_item(SLOT_RESULT)
                .is(&vanilla_items::IRON_INGOT)
        );
    }

    menu.clicked(Click::QuickMove { slot: SLOT_RESULT }, &player);

    let container = furnace_container(&furnace);
    let mut container = container.lock();
    assert!(container.get_item(SLOT_RESULT).is_empty());
    assert!(
        container.take_recipes_used().is_empty(),
        "the experience should be paid out and forgotten"
    );
    assert!(
        player
            .inventory
            .lock()
            .get_items()
            .iter()
            .any(|item| item.is(&vanilla_items::IRON_INGOT))
    );
}

#[test]
fn lighting_the_fire_updates_the_block_state_and_keeps_the_contents() {
    let (world, _player, pos, _menu) = test_furnace("furnace_menu_lit_state");
    let furnace = furnace_entity(&world, pos);
    {
        let container = furnace_container(&furnace);
        let mut container = container.lock();
        container.set_item(SLOT_INPUT, ItemStack::new(&vanilla_items::RAW_IRON));
        container.set_item(SLOT_FUEL, ItemStack::new(&vanilla_items::COAL));
    }
    assert!(
        !world
            .get_block_state(pos)
            .get_value(&BlockStateProperties::LIT)
    );

    furnace.tick(&world);

    assert!(
        world
            .get_block_state(pos)
            .get_value(&BlockStateProperties::LIT)
    );
    // The block state change must not take the block entity down with it.
    let furnace = furnace_entity(&world, pos);
    let container = furnace_container(&furnace);
    let container = container.lock();
    assert!(container.get_item(SLOT_INPUT).is(&vanilla_items::RAW_IRON));
    assert_eq!(container.lit_total_time(), 1600);
}

#[test]
fn the_result_slot_refuses_items() {
    let (_world, _player, _pos, menu) = test_furnace("furnace_menu_result_refuses");

    let slots = menu.behavior().slots();
    assert!(!slots[SLOT_RESULT].may_place(&ItemStack::new(&vanilla_items::IRON_INGOT)));
    assert!(slots[SLOT_FUEL].may_place(&ItemStack::new(&vanilla_items::COAL)));
    assert!(!slots[SLOT_FUEL].may_place(&ItemStack::new(&vanilla_items::IRON_INGOT)));
    assert!(slots[SLOT_INPUT].may_place(&ItemStack::new(&vanilla_items::RAW_IRON)));
}

#[test]
fn validity_requires_the_furnace_and_interaction_range() {
    let (world, player, pos, menu) = test_furnace("furnace_menu_validity");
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
