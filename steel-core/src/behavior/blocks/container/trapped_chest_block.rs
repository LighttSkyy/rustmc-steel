//! Trapped chest block behavior.
//!
//! Mirrors vanilla `TrappedChestBlock`, which extends `ChestBlock` and only
//! adds a redstone signal equal to how many players have it open. Rust has no
//! inheritance, so the chest behavior is held inside and delegated to.

use std::sync::{Arc, Weak};

use steel_macros::block_behavior;
use steel_registry::blocks::BlockRef;
use steel_registry::blocks::properties::Direction;
use steel_registry::sound_event::SoundEventRef;
use steel_registry::{vanilla_block_entity_types, vanilla_custom_stats};
use steel_utils::{BlockPos, BlockStateId, Downcast as _};

use crate::behavior::InventoryAccess;
use crate::behavior::block::{BlockBehavior, BlockEntityCreation};
use crate::behavior::context::{BlockHitResult, BlockPlaceContext, InteractionResult};
use crate::block_entity::entities::ChestBlockEntity;
use crate::player::Player;
use crate::world::{LevelReader, ScheduledTickAccess, SignalQueryContext, World};

use super::chest_block::ChestBlock;

/// The strongest signal a trapped chest emits.
const MAX_SIGNAL: i32 = 15;

/// Behavior for trapped chest blocks.
#[block_behavior]
pub struct TrappedChestBlock {
    #[json_arg(sound_events, json = "open_sound")]
    open_sound: SoundEventRef,
    #[json_arg(sound_events, json = "close_sound")]
    close_sound: SoundEventRef,
    /// Everything a trapped chest shares with a plain one.
    chest: ChestBlock,
}

impl TrappedChestBlock {
    /// Creates a new trapped chest block behavior.
    #[must_use]
    pub const fn new(
        block: BlockRef,
        open_sound: SoundEventRef,
        close_sound: SoundEventRef,
    ) -> Self {
        Self {
            open_sound,
            close_sound,
            chest: ChestBlock::of_kind(
                block,
                open_sound,
                close_sound,
                &vanilla_block_entity_types::TRAPPED_CHEST,
                &vanilla_custom_stats::TRIGGER_TRAPPED_CHEST,
            ),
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
}

/// Returns how many players have the chest at `pos` open.
///
/// Mirrors vanilla `ChestBlockEntity.getOpenCount`.
fn open_count(world: &dyn LevelReader, pos: BlockPos) -> i32 {
    world
        .get_block_entity(pos)
        .and_then(|block_entity| {
            block_entity
                .downcast_ref::<ChestBlockEntity>()
                .map(ChestBlockEntity::opener_count)
        })
        .unwrap_or(0)
}

impl BlockBehavior for TrappedChestBlock {
    fn get_state_for_placement(&self, context: &BlockPlaceContext<'_>) -> Option<BlockStateId> {
        self.chest.get_state_for_placement(context)
    }

    fn update_shape(
        &self,
        state: BlockStateId,
        world: &dyn ScheduledTickAccess,
        pos: BlockPos,
        direction: Direction,
        neighbor_pos: BlockPos,
        neighbor_state: BlockStateId,
    ) -> BlockStateId {
        self.chest
            .update_shape(state, world, pos, direction, neighbor_pos, neighbor_state)
    }

    fn use_without_item(
        &self,
        state: BlockStateId,
        world: &Arc<World>,
        pos: BlockPos,
        player: &Player,
        hit_result: &BlockHitResult,
        inv: &mut InventoryAccess,
    ) -> InteractionResult {
        self.chest
            .use_without_item(state, world, pos, player, hit_result, inv)
    }

    fn trigger_event(
        &self,
        state: BlockStateId,
        world: &Arc<World>,
        pos: BlockPos,
        param_a: i32,
        param_b: i32,
    ) -> bool {
        self.chest
            .trigger_event(state, world, pos, param_a, param_b)
    }

    fn new_block_entity(
        &self,
        level: Weak<World>,
        pos: BlockPos,
        state: BlockStateId,
    ) -> BlockEntityCreation {
        self.chest.new_block_entity(level, pos, state)
    }

    fn has_analog_output_signal(&self, state: BlockStateId) -> bool {
        self.chest.has_analog_output_signal(state)
    }

    fn get_analog_output_signal(
        &self,
        state: BlockStateId,
        world: &dyn LevelReader,
        pos: BlockPos,
        direction: Direction,
    ) -> i32 {
        self.chest
            .get_analog_output_signal(state, world, pos, direction)
    }

    fn is_signal_source(&self, _state: BlockStateId, _context: SignalQueryContext) -> bool {
        true
    }

    fn get_own_signal(
        &self,
        _state: BlockStateId,
        world: &dyn LevelReader,
        pos: BlockPos,
        _context: SignalQueryContext,
    ) -> i32 {
        open_count(world, pos).clamp(0, MAX_SIGNAL)
    }

    fn get_direct_signal(
        &self,
        state: BlockStateId,
        world: &dyn LevelReader,
        pos: BlockPos,
        direction: Direction,
        context: SignalQueryContext,
    ) -> i32 {
        if direction == Direction::Up {
            self.get_signal(state, world, pos, direction, context)
        } else {
            0
        }
    }
}
