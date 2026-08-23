use steel_registry::{init_vanilla_registry, vanilla_blocks};

use steel_registry::sound_events;
use steel_utils::types::UpdateFlags;

use steel_utils::ChunkPos;

use crate::behavior::init_behaviors;
use crate::block_entity::init_block_entities;
use crate::test_support::{fresh_test_world, insert_ready_full_chunk};

use super::*;

/// The behavior registered for `minecraft:chest`.
fn chest_behavior() -> ChestBlock {
    ChestBlock::new(
        &vanilla_blocks::CHEST,
        &sound_events::BLOCK_CHEST_OPEN,
        &sound_events::BLOCK_CHEST_CLOSE,
    )
}

/// A world with a chest already standing at `pos`, facing north.
fn chest_world(key: &'static str) -> (Arc<World>, BlockPos) {
    init_vanilla_registry();
    init_behaviors();
    init_block_entities();
    let world = fresh_test_world(key);
    let pos = BlockPos::new(8, 64, 8);
    insert_ready_full_chunk(&world, ChunkPos::from_block_pos(pos));
    (world, pos)
}

/// The state a chest of `chest_type` facing `facing` would have.
fn chest_state(facing: Direction, chest_type: ChestType) -> BlockStateId {
    vanilla_blocks::CHEST
        .default_state()
        .set_value(FACING, facing)
        .set_value(TYPE, chest_type)
}

#[test]
fn a_lone_chest_is_placed_single_and_facing_the_player() {
    let (_world, _pos) = chest_world("chest_single_state");
    let state = chest_state(Direction::North, ChestType::Single);

    assert_eq!(state.get_value(TYPE), ChestType::Single);
    // A single chest reports the side a RIGHT half would connect on.
    assert_eq!(connected_direction(state), Direction::West);
}

#[test]
fn the_two_halves_point_at_each_other() {
    // A north-facing pair: the LEFT half connects east, the RIGHT half west.
    let right = chest_state(Direction::North, ChestType::Right);
    let left = chest_state(Direction::North, ChestType::Left);

    assert_eq!(connected_direction(left), Direction::East);
    assert_eq!(connected_direction(right), Direction::West);
    assert_eq!(
        connected_direction(right),
        connected_direction(left).opposite()
    );
}

#[test]
fn placing_beside_a_single_chest_forms_a_pair() {
    let (world, pos) = chest_world("chest_pairs_on_placement");
    let facing = Direction::North;
    // A single chest already standing to the east.
    world.set_block(
        Direction::East.relative(pos),
        chest_state(facing, ChestType::Single),
        UpdateFlags::UPDATE_ALL,
    );

    let chest_block = chest_behavior();

    assert_eq!(
        chest_block.chest_type(world.as_ref(), pos, facing),
        ChestType::Left,
        "a north-facing chest with a partner to its east becomes the left half"
    );
}

#[test]
fn a_chest_does_not_pair_with_a_chest_facing_elsewhere() {
    let (world, pos) = chest_world("chest_ignores_mismatched_facing");
    world.set_block(
        Direction::East.relative(pos),
        chest_state(Direction::South, ChestType::Single),
        UpdateFlags::UPDATE_ALL,
    );

    let chest_block = chest_behavior();

    assert_eq!(
        chest_block.chest_type(world.as_ref(), pos, Direction::North),
        ChestType::Single
    );
}

#[test]
fn losing_a_partner_turns_the_other_half_single() {
    let (world, pos) = chest_world("chest_unpairs_on_removal");
    let chest_block = chest_behavior();

    // A north-facing LEFT half connects east; that neighbour just became air.
    let left = chest_state(Direction::North, ChestType::Left);
    let updated = chest_block.update_shape(
        left,
        &world,
        pos,
        Direction::East,
        Direction::East.relative(pos),
        vanilla_blocks::AIR.default_state(),
    );

    assert_eq!(updated.get_value(TYPE), ChestType::Single);
}

#[test]
fn a_single_chest_beside_a_half_joins_it() {
    let (world, pos) = chest_world("chest_joins_existing_half");
    let chest_block = chest_behavior();

    // The neighbour to the east is a north-facing RIGHT half, which connects
    // west — straight back at us.
    let neighbour = chest_state(Direction::North, ChestType::Right);
    let updated = chest_block.update_shape(
        chest_state(Direction::North, ChestType::Single),
        &world,
        pos,
        Direction::East,
        Direction::East.relative(pos),
        neighbour,
    );

    assert_eq!(
        updated.get_value(TYPE),
        ChestType::Left,
        "the free chest becomes the opposite half of its new partner"
    );
}

#[test]
fn the_lid_counts_viewers_on_every_half() {
    init_vanilla_registry();
    let left_openers = Arc::new(AtomicI32::new(0));
    let right_openers = Arc::new(AtomicI32::new(0));
    let lid = ChestLid {
        // No world: the sounds and block events are skipped, the counting is not.
        world: Weak::new(),
        block: &vanilla_blocks::CHEST,
        open_sound: &sound_events::BLOCK_CHEST_OPEN,
        close_sound: &sound_events::BLOCK_CHEST_CLOSE,
        halves: vec![
            (BlockPos::new(0, 64, 0), None, Arc::clone(&right_openers)),
            (BlockPos::new(1, 64, 0), None, Arc::clone(&left_openers)),
        ],
    };

    lid.viewer_opened();
    lid.viewer_opened();
    assert_eq!(right_openers.load(Ordering::Relaxed), 2);
    assert_eq!(left_openers.load(Ordering::Relaxed), 2);

    lid.viewer_closed();
    assert_eq!(right_openers.load(Ordering::Relaxed), 1);

    lid.viewer_closed();
    lid.viewer_closed();
    assert_eq!(
        right_openers.load(Ordering::Relaxed),
        0,
        "an extra close never drives the count below zero"
    );
    assert_eq!(left_openers.load(Ordering::Relaxed), 0);
}

#[test]
fn only_the_right_half_of_a_pair_makes_a_sound() {
    let pos = BlockPos::new(4, 64, 4);
    let right = chest_state(Direction::North, ChestType::Right);
    let left = chest_state(Direction::North, ChestType::Left);

    assert_eq!(
        sound_position(left, pos),
        None,
        "vanilla stays silent for the left half so a pair is heard once"
    );

    let sound_pos = sound_position(right, pos).expect("the right half carries the sound");
    // A north-facing RIGHT half connects west, so the sound sits half a block
    // west of its own centre — between the two halves.
    assert!((sound_pos.x - 4.0).abs() < 1e-9, "got {sound_pos:?}");
    assert!((sound_pos.z - 4.5).abs() < 1e-9, "got {sound_pos:?}");

    let single = chest_state(Direction::North, ChestType::Single);
    let single_pos = sound_position(single, pos).expect("a single chest sounds at its centre");
    assert!((single_pos.x - 4.5).abs() < 1e-9);
    assert!((single_pos.z - 4.5).abs() < 1e-9);
}
