//! Chest block behavior.
//!
//! Mirrors vanilla `ChestBlock`: horizontal facing, single/left/right pairing
//! with a neighbouring chest, waterlogging, and a 27- or 54-slot menu.

use std::sync::{
    Arc, Weak,
    atomic::{AtomicI32, Ordering},
};

use glam::DVec3;

use steel_macros::block_behavior;
use steel_protocol::packets::game::SoundSource;
use steel_registry::block_entity_type::BlockEntityTypeRef;
use steel_registry::blocks::BlockRef;
use steel_registry::blocks::block_state_ext::BlockStateExt;
use steel_registry::blocks::properties::{
    BlockStateProperties, BoolProperty, ChestType, Direction, EnumProperty,
};
use steel_registry::sound_event::SoundEventRef;
use steel_registry::stat::custom::CustomStatRef;
use steel_registry::{vanilla_block_entity_types, vanilla_custom_stats};
use steel_utils::{BlockPos, BlockStateId, Downcast as _, translations};
use text_components::TextComponent;

use crate::behavior::InventoryAccess;
use crate::behavior::block::{
    BlockBehavior, BlockEntityCreation, schedule_water_tick_if_waterlogged,
};
use crate::behavior::context::{BlockHitResult, BlockPlaceContext, InteractionResult};
use crate::block_entity::entities::ChestBlockEntity;
use crate::block_entity::{BLOCK_ENTITIES, SharedBlockEntity};
use crate::inventory::container::Container;
use crate::inventory::lock::{ContainerLockGuard, ContainerRef};
use crate::inventory::menu::kinds::{ContainerLid, chest_with_lid, double_chest};
use crate::player::Player;
use crate::world::{LevelReader, ScheduledTickAccess, World, is_redstone_conductor};

/// Which way the chest faces.
const FACING: &EnumProperty<Direction> = &BlockStateProperties::HORIZONTAL_FACING;
/// Whether the chest is single, or the left or right half of a double chest.
const TYPE: &EnumProperty<ChestType> = &BlockStateProperties::CHEST_TYPE;
/// Whether the chest is waterlogged.
const WATERLOGGED: &BoolProperty = &BlockStateProperties::WATERLOGGED;

/// Behavior for chest blocks.
#[block_behavior]
pub struct ChestBlock {
    block: BlockRef,
    #[json_arg(sound_events, json = "open_sound")]
    open_sound: SoundEventRef,
    #[json_arg(sound_events, json = "close_sound")]
    close_sound: SoundEventRef,
    /// The block entity this chest creates. Trapped chests use their own.
    block_entity_type: BlockEntityTypeRef,
    /// The statistic opening this chest awards.
    open_stat: CustomStatRef,
}

impl ChestBlock {
    /// Creates a new chest block behavior.
    #[must_use]
    pub const fn new(
        block: BlockRef,
        open_sound: SoundEventRef,
        close_sound: SoundEventRef,
    ) -> Self {
        Self::of_kind(
            block,
            open_sound,
            close_sound,
            &vanilla_block_entity_types::CHEST,
            &vanilla_custom_stats::OPEN_CHEST,
        )
    }

    /// Creates a chest behavior backed by a specific block entity and statistic.
    ///
    /// Vanilla reaches this through `ChestBlock`'s protected constructor; the
    /// trapped chest is the only subclass that uses it.
    #[must_use]
    pub const fn of_kind(
        block: BlockRef,
        open_sound: SoundEventRef,
        close_sound: SoundEventRef,
        block_entity_type: BlockEntityTypeRef,
        open_stat: CustomStatRef,
    ) -> Self {
        Self {
            block,
            open_sound,
            close_sound,
            block_entity_type,
            open_stat,
        }
    }

    /// The sound vanilla plays when this chest opens.
    #[must_use]
    pub const fn open_sound(&self) -> SoundEventRef {
        self.open_sound
    }

    /// The sound vanilla plays when this chest closes.
    #[must_use]
    pub const fn close_sound(&self) -> SoundEventRef {
        self.close_sound
    }

    /// Whether `state` is a chest of this same kind, i.e. one this block pairs with.
    ///
    /// Mirrors vanilla `ChestBlock.chestCanConnectTo`.
    fn can_connect_to(&self, state: BlockStateId) -> bool {
        state.get_block() == self.block
    }

    /// Returns the facing of a single chest next to `pos` in `neighbour_direction`.
    ///
    /// Mirrors vanilla `ChestBlock.candidatePartnerFacing`.
    fn candidate_partner_facing(
        &self,
        world: &dyn LevelReader,
        pos: BlockPos,
        neighbour_direction: Direction,
    ) -> Option<Direction> {
        let state = world.get_block_state(neighbour_direction.relative(pos));
        if self.can_connect_to(state) && state.get_value(TYPE) == ChestType::Single {
            Some(state.get_value(FACING))
        } else {
            None
        }
    }

    /// Picks the half a freshly placed chest becomes.
    ///
    /// Mirrors vanilla `ChestBlock.getChestType`.
    fn chest_type(&self, world: &dyn LevelReader, pos: BlockPos, facing: Direction) -> ChestType {
        if self.candidate_partner_facing(world, pos, facing.rotate_y_clockwise()) == Some(facing) {
            ChestType::Left
        } else if self.candidate_partner_facing(world, pos, facing.rotate_y_counter_clockwise())
            == Some(facing)
        {
            ChestType::Right
        } else {
            ChestType::Single
        }
    }
}

/// Returns the direction of the other half of a double chest.
///
/// Mirrors vanilla `ChestBlock.getConnectedDirection`.
#[must_use]
pub fn connected_direction(state: BlockStateId) -> Direction {
    let facing = state.get_value(FACING);
    if state.get_value(TYPE) == ChestType::Left {
        facing.rotate_y_clockwise()
    } else {
        facing.rotate_y_counter_clockwise()
    }
}

/// One half of an open chest: what it holds, and what its lid needs.
struct ChestHalf {
    container: ContainerRef,
    pos: BlockPos,
    /// Where this half wants its open/close sound, if it is the half that
    /// plays one. Vanilla stays silent for the `LEFT` half of a pair.
    sound_pos: Option<DVec3>,
    openers: Arc<AtomicI32>,
}

/// Returns the chest halves at `pos`, in vanilla slot order.
///
/// A single chest yields one half. A double chest yields the `Right` half
/// first, matching vanilla's `CompoundContainer(first, second)` slot order.
fn chest_halves(state: BlockStateId, world: &Arc<World>, pos: BlockPos) -> Vec<ChestHalf> {
    let Some(own) = chest_half(state, world, pos) else {
        return Vec::new();
    };

    let chest_type = state.get_value(TYPE);
    if chest_type == ChestType::Single {
        return vec![own];
    }

    let other_pos = connected_direction(state).relative(pos);
    let other_state = world.get_block_state(other_pos);
    // A half whose partner was replaced behaves as a single chest until the
    // neighbour update rewrites its type. Vanilla's `DoubleBlockCombiner` also
    // insists the partner is the opposite half and faces the same way.
    if other_state.get_block() != state.get_block()
        || other_state.get_value(TYPE) == ChestType::Single
        || other_state.get_value(TYPE) == chest_type
        || other_state.get_value(FACING) != state.get_value(FACING)
    {
        return vec![own];
    }
    let Some(other) = chest_half(other_state, world, other_pos) else {
        return vec![own];
    };

    // Vanilla's `DoubleBlockCombiner` puts the RIGHT half first.
    if chest_type == ChestType::Right {
        vec![own, other]
    } else {
        vec![other, own]
    }
}

/// Reads one chest half out of the world, if a chest block entity lives there.
fn chest_half(state: BlockStateId, world: &Arc<World>, pos: BlockPos) -> Option<ChestHalf> {
    let block_entity: SharedBlockEntity = world.get_block_entity(pos)?;
    let chest = block_entity.downcast_ref::<ChestBlockEntity>()?;
    Some(ChestHalf {
        container: block_entity.container_ref()?,
        pos,
        sound_pos: sound_position(state, pos),
        openers: chest.openers(),
    })
}

/// Where vanilla plays this chest half's open and close sound.
///
/// Mirrors `ChestBlockEntity.playSound`: the `LEFT` half stays silent so a
/// double chest is heard once, from the midpoint between the two halves.
fn sound_position(state: BlockStateId, pos: BlockPos) -> Option<DVec3> {
    let chest_type = state.get_value(TYPE);
    if chest_type == ChestType::Left {
        return None;
    }

    let mut center = DVec3::new(
        f64::from(pos.x()) + 0.5,
        f64::from(pos.y()) + 0.5,
        f64::from(pos.z()) + 0.5,
    );
    if chest_type == ChestType::Right {
        let (step_x, step_z) = connected_direction(state).offset_xz();
        center.x += f64::from(step_x) * 0.5;
        center.z += f64::from(step_z) * 0.5;
    }
    Some(center)
}

/// Returns whether a chest at `pos` refuses to open.
///
/// Mirrors vanilla `ChestBlock.isChestBlockedAt`, minus the sitting-cat half:
/// Steel has no cats yet.
fn is_chest_blocked_at(world: &Arc<World>, pos: BlockPos) -> bool {
    let above = pos.above();
    is_redstone_conductor(world.as_ref(), world.get_block_state(above), above)
}

/// The lid of an open chest, single or double.
///
/// Stands in for vanilla's `ContainerOpenersCounter`: it counts viewers per
/// half, plays the open and close sounds on the first and last one, and sends
/// block event 1 so clients animate the lid.
struct ChestLid {
    world: Weak<World>,
    block: BlockRef,
    open_sound: SoundEventRef,
    close_sound: SoundEventRef,
    halves: Vec<(BlockPos, Option<DVec3>, Arc<AtomicI32>)>,
}

impl ChestLid {
    fn signal(&self, count: i32, sound_pos: Option<DVec3>, pos: BlockPos, opening: bool) {
        let Some(world) = self.world.upgrade() else {
            return;
        };
        if let Some(sound_pos) = sound_pos {
            let sound = if opening {
                self.open_sound
            } else {
                self.close_sound
            };
            let pitch = rand::random::<f32>() * 0.1 + 0.9;
            world.play_sound_at(sound, SoundSource::Blocks, sound_pos, 0.5, pitch, None);
        }
        world.block_event(pos, self.block, 1, count);
    }
}

impl ContainerLid for ChestLid {
    fn viewer_opened(&self) {
        for (pos, sound_pos, openers) in &self.halves {
            let count = openers.fetch_add(1, Ordering::Relaxed) + 1;
            self.signal(count, sound_pos.filter(|_| count == 1), *pos, true);
        }
    }

    fn viewer_closed(&self) {
        for (pos, sound_pos, openers) in &self.halves {
            let count = (openers.fetch_sub(1, Ordering::Relaxed) - 1).max(0);
            openers.store(count, Ordering::Relaxed);
            self.signal(count, sound_pos.filter(|_| count == 0), *pos, false);
        }
    }
}

impl BlockBehavior for ChestBlock {
    fn get_state_for_placement(&self, context: &BlockPlaceContext<'_>) -> Option<BlockStateId> {
        let mut chest_type = ChestType::Single;
        let mut facing = context.horizontal_direction().opposite();
        let secondary_use = context.is_secondary_use_active();
        let clicked_face = context.clicked_face();
        let pos = context.place_pos();

        if clicked_face.is_horizontal()
            && secondary_use
            && let Some(neighbour_facing) =
                self.candidate_partner_facing(&**context.world, pos, clicked_face.opposite())
            && neighbour_facing.axis() != clicked_face.axis()
        {
            facing = neighbour_facing;
            chest_type = if facing.rotate_y_counter_clockwise() == clicked_face.opposite() {
                ChestType::Right
            } else {
                ChestType::Left
            };
        }

        if chest_type == ChestType::Single && !secondary_use {
            chest_type = self.chest_type(&**context.world, pos, facing);
        }

        Some(
            self.block
                .default_state()
                .set_value(FACING, facing)
                .set_value(TYPE, chest_type)
                .set_value(WATERLOGGED, context.is_water_source()),
        )
    }

    fn update_shape(
        &self,
        state: BlockStateId,
        world: &dyn ScheduledTickAccess,
        pos: BlockPos,
        direction: Direction,
        _neighbor_pos: BlockPos,
        neighbor_state: BlockStateId,
    ) -> BlockStateId {
        schedule_water_tick_if_waterlogged(state, world, pos);

        if self.can_connect_to(neighbor_state) && direction.is_horizontal() {
            let neighbour_type = neighbor_state.get_value(TYPE);
            if state.get_value(TYPE) == ChestType::Single
                && neighbour_type != ChestType::Single
                && state.get_value(FACING) == neighbor_state.get_value(FACING)
                && connected_direction(neighbor_state) == direction.opposite()
            {
                return state.set_value(TYPE, opposite_half(neighbour_type));
            }
        } else if connected_direction(state) == direction {
            return state.set_value(TYPE, ChestType::Single);
        }

        state
    }

    fn use_without_item(
        &self,
        state: BlockStateId,
        world: &Arc<World>,
        pos: BlockPos,
        player: &Player,
        _hit_result: &BlockHitResult,
        _inv: &mut InventoryAccess,
    ) -> InteractionResult {
        let halves = chest_halves(state, world, pos);
        let [first, rest @ ..] = halves.as_slice() else {
            return InteractionResult::Pass;
        };
        // Vanilla checks every half: a blocked partner keeps the pair shut.
        if halves
            .iter()
            .any(|half| is_chest_blocked_at(world, half.pos))
        {
            return InteractionResult::Success;
        }

        let lid: Arc<dyn ContainerLid> = Arc::new(ChestLid {
            world: Arc::downgrade(world),
            block: self.block,
            open_sound: self.open_sound,
            close_sound: self.close_sound,
            halves: halves
                .iter()
                .map(|half| (half.pos, half.sound_pos, Arc::clone(&half.openers)))
                .collect(),
        });

        let inventory = player.inventory.clone();
        let first_container = first.container.clone();
        match rest {
            [second] => {
                let second_container = second.container.clone();
                player.open_menu(
                    TextComponent::translated(translations::CONTAINER_CHEST_DOUBLE.msg()),
                    move |context| {
                        double_chest(
                            inventory,
                            context.container_id,
                            first_container.clone(),
                            second_container.clone(),
                            Some(Arc::clone(&lid)),
                        )
                    },
                );
            }
            _ => {
                player.open_menu(
                    TextComponent::translated(translations::CONTAINER_CHEST.msg()),
                    move |context| {
                        chest_with_lid(
                            inventory,
                            context.container_id,
                            first_container.clone(),
                            Arc::clone(&lid),
                        )
                    },
                );
            }
        }

        player.award_custom_stat(self.open_stat);

        // TODO: Anger nearby piglins (PiglinAi.angerNearbyPiglins).
        // TODO: A cat sitting on the chest should block it too, once Steel has cats.

        InteractionResult::Success
    }

    /// Forwards the lid event to clients.
    ///
    /// Mirrors `ChestBlockEntity.triggerEvent`, which accepts event 1 so
    /// `Level.blockEvent` publishes it.
    fn trigger_event(
        &self,
        _state: BlockStateId,
        _world: &Arc<World>,
        _pos: BlockPos,
        param_a: i32,
        _param_b: i32,
    ) -> bool {
        param_a == 1
    }

    fn new_block_entity(
        &self,
        level: Weak<World>,
        pos: BlockPos,
        state: BlockStateId,
    ) -> BlockEntityCreation {
        BlockEntityCreation::from_registered_factory(BLOCK_ENTITIES.create(
            self.block_entity_type,
            level,
            pos,
            state,
        ))
    }

    fn has_analog_output_signal(&self, _state: BlockStateId) -> bool {
        true
    }

    fn get_analog_output_signal(
        &self,
        state: BlockStateId,
        world: &dyn LevelReader,
        pos: BlockPos,
        _direction: Direction,
    ) -> i32 {
        let Some(own) = world
            .get_block_entity(pos)
            .and_then(ContainerRef::from_block_entity)
        else {
            return 0;
        };

        let mut halves = vec![own];
        if state.get_value(TYPE) != ChestType::Single {
            let other_pos = connected_direction(state).relative(pos);
            if world.get_block_state(other_pos).get_block() == state.get_block()
                && let Some(other) = world
                    .get_block_entity(other_pos)
                    .and_then(ContainerRef::from_block_entity)
            {
                halves.push(other);
            }
        }

        let refs: Vec<&ContainerRef> = halves.iter().collect();
        let guard = ContainerLockGuard::lock_all(&refs);
        // Vanilla reads the pair through one `CompoundContainer`, so a double
        // chest is rated by how full both halves are together.
        let mut total_fill = 0.0_f32;
        let mut total_size = 0;
        for half in &halves {
            if let Some(container) = guard.get(half.container_id()) {
                total_fill += container_fill(container);
                total_size += container.get_container_size();
            }
        }

        if total_size == 0 {
            return 0;
        }
        let fraction = total_fill / total_size as f32;
        (fraction * 14.0).floor() as i32 + i32::from(total_fill > 0.0)
    }
}

/// Returns the half a chest becomes when it pairs with `chest_type`.
///
/// Mirrors vanilla `ChestType.getOpposite`.
const fn opposite_half(chest_type: ChestType) -> ChestType {
    match chest_type {
        ChestType::Single => ChestType::Single,
        ChestType::Left => ChestType::Right,
        ChestType::Right => ChestType::Left,
    }
}

/// Returns how full a container is, in vanilla's fractional-stack units.
fn container_fill(container: &dyn Container) -> f32 {
    let mut fill = 0.0_f32;
    for slot in 0..container.get_container_size() {
        let stack = container.get_item(slot);
        if !stack.is_empty() {
            fill += stack.count() as f32 / container.get_max_stack_size_for_item(stack) as f32;
        }
    }
    fill
}

#[cfg(test)]
mod tests;
