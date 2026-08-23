//! Clientbound combat-enter packet — tells the client a fight started.

use steel_macros::{ClientPacket, WriteTo};
use steel_registry::packets::play::C_PLAYER_COMBAT_ENTER;

/// Sent when a living entity first lands a blow on the player.
///
/// The packet has no fields; vanilla sends a single shared instance.
#[derive(ClientPacket, WriteTo, Clone, Debug, Default)]
#[packet_id(Play = C_PLAYER_COMBAT_ENTER)]
pub struct CPlayerCombatEnter;
