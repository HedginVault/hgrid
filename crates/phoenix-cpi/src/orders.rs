//! Order packets, cancel modes, conditional orders and the fill summary.
use anchor_lang::{prelude::*, solana_program::program::get_return_data};

use crate::{
    accounts::{read_u16, read_u64},
    constants::*,
    error::PhoenixCpiError,
    validate,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoenixSide {
    Bid,
    Ask,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoenixSelfTradeBehavior {
    Abort,
    CancelProvide,
    DecrementTake,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoenixCancelId {
    pub node_pointer: u32,
    pub price_in_ticks: u64,
    pub order_sequence_number: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq)]
pub enum PhoenixCancelMode {
    All,
    UpTo {
        side: PhoenixSide,
        num_orders_to_cancel: Option<u64>,
        tick_limit: Option<u64>,
    },
    ById {
        orders: Vec<PhoenixCancelId>,
    },
}

#[derive(AnchorSerialize)]
struct CancelUpToArgs {
    side: PhoenixSide,
    num_orders_to_cancel: Option<u64>,
    tick_limit: Option<u64>,
}

impl PhoenixCancelMode {
    pub fn instruction_data(&self) -> Result<Vec<u8>> {
        match self {
            Self::All => Ok(ix_discriminator::CANCEL_ALL.to_vec()),
            Self::UpTo {
                side,
                num_orders_to_cancel,
                tick_limit,
            } => instruction_data(
                ix_discriminator::CANCEL_UP_TO,
                &CancelUpToArgs {
                    side: *side,
                    num_orders_to_cancel: *num_orders_to_cancel,
                    tick_limit: *tick_limit,
                },
            ),
            Self::ById { orders } => {
                validate!(
                    !orders.is_empty() && orders.len() <= MAX_CANCEL_ORDER_IDS,
                    PhoenixCpiError::InvalidInstructionData
                )?;

                instruction_data(ix_discriminator::CANCEL_ORDERS_BY_ID, orders)
            }
        }
    }
}

/// Borsh mirror of Phoenix's `OrderPacketKind`, variant order is the wire tag.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderPacket {
    PostOnly {
        side: PhoenixSide,
        price_in_ticks: u64,
        num_base_lots: u64,
        client_order_id: u128,
        slide: bool,
        last_valid_slot: Option<u64>,
        order_flags: u8,
        cancel_existing: bool,
    },
    Limit {
        side: PhoenixSide,
        price_in_ticks: u64,
        num_base_lots: u64,
        self_trade_behavior: PhoenixSelfTradeBehavior,
        match_limit: Option<u64>,
        client_order_id: u128,
        last_valid_slot: Option<u64>,
        order_flags: u8,
        cancel_existing: bool,
    },
    ImmediateOrCancel {
        side: PhoenixSide,
        price_in_ticks: Option<u64>,
        num_base_lots: u64,
        num_quote_lots: Option<u64>,
        min_base_lots_to_fill: u64,
        min_quote_lots_to_fill: u64,
        self_trade_behavior: PhoenixSelfTradeBehavior,
        match_limit: Option<u64>,
        client_order_id: u128,
        last_valid_slot: Option<u64>,
        order_flags: u8,
        cancel_existing: bool,
    },
}

impl OrderPacket {
    pub fn order_flags(reduce_only: bool) -> u8 {
        if reduce_only {
            ORDER_FLAG_REDUCE_ONLY
        } else {
            ORDER_FLAG_NONE
        }
    }

    /// A post-only order that is rejected rather than slid when it would cross.
    pub fn post_only(
        side: PhoenixSide,
        price_in_ticks: u64,
        num_base_lots: u64,
        client_order_id: u128,
    ) -> Self {
        Self::PostOnly {
            side,
            price_in_ticks,
            num_base_lots,
            client_order_id,
            slide: false,
            last_valid_slot: None,
            order_flags: ORDER_FLAG_NONE,
            cancel_existing: false,
        }
    }

    /// A plain limit order: rests, or takes at the limit price or better; a self-trade cancels
    /// the resting side.
    pub fn limit(
        side: PhoenixSide,
        price_in_ticks: u64,
        num_base_lots: u64,
        client_order_id: u128,
    ) -> Self {
        Self::Limit {
            side,
            price_in_ticks,
            num_base_lots,
            self_trade_behavior: PhoenixSelfTradeBehavior::CancelProvide,
            match_limit: None,
            client_order_id,
            last_valid_slot: None,
            order_flags: ORDER_FLAG_NONE,
            cancel_existing: false,
        }
    }

    /// An IOC capped at `worst_price_in_ticks` that fills at least `min_base_lots_to_fill`.
    pub fn ioc(
        side: PhoenixSide,
        worst_price_in_ticks: u64,
        num_base_lots: u64,
        min_base_lots_to_fill: u64,
        reduce_only: bool,
    ) -> Self {
        Self::ImmediateOrCancel {
            side,
            price_in_ticks: Some(worst_price_in_ticks),
            num_base_lots,
            num_quote_lots: None,
            min_base_lots_to_fill,
            min_quote_lots_to_fill: 0,
            self_trade_behavior: PhoenixSelfTradeBehavior::Abort,
            match_limit: None,
            client_order_id: 0,
            last_valid_slot: None,
            order_flags: Self::order_flags(reduce_only),
            cancel_existing: false,
        }
    }

    pub fn instruction_data(&self) -> Result<Vec<u8>> {
        let discriminator = match self {
            Self::ImmediateOrCancel { .. } => ix_discriminator::PLACE_MARKET_ORDER,
            Self::PostOnly { .. } | Self::Limit { .. } => ix_discriminator::PLACE_LIMIT_ORDER,
        };

        instruction_data(discriminator, self)
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoenixTriggerKind {
    Ioc,
    Limit,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoenixTriggerOrder {
    pub trade_side: PhoenixSide,
    pub kind: PhoenixTriggerKind,
    pub trigger_price_in_ticks: u64,
    /// Worst price of the order sent when the trigger fires.
    pub execution_price_in_ticks: u64,
}

impl PhoenixTriggerOrder {
    fn args(&self, trigger_direction: TriggerDirection) -> TriggerOrderArgs {
        TriggerOrderArgs {
            trigger_direction,
            trade_side: self.trade_side,
            order_kind: self.kind,
            trigger_price: self.trigger_price_in_ticks,
            execution_price: self.execution_price_in_ticks,
        }
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoenixConditionalSize {
    BaseLots(u64),
    /// Share of the position, 1 to 100.
    Percent(u8),
}

/// Take-profit and stop-loss of a position, priced in Phoenix ticks.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoenixPositionConditionalOrder {
    pub asset_id: u32,
    /// Fires when the price rises through its trigger.
    pub greater: Option<PhoenixTriggerOrder>,
    /// Fires when the price falls through its trigger.
    pub less: Option<PhoenixTriggerOrder>,
    pub size: PhoenixConditionalSize,
}

impl PhoenixPositionConditionalOrder {
    pub fn instruction_data(&self) -> Result<Vec<u8>> {
        let (size_base_lots, size_percent, is_valid_size) = match self.size {
            PhoenixConditionalSize::BaseLots(base_lots) => (Some(base_lots), None, base_lots > 0),
            PhoenixConditionalSize::Percent(percent) => {
                (None, Some(percent), (1..=100).contains(&percent))
            }
        };

        validate!(
            (self.greater.is_some() || self.less.is_some()) && is_valid_size,
            PhoenixCpiError::InvalidPhoenixConditionalOrder
        )?;

        instruction_data(
            ix_discriminator::PLACE_POSITION_CONDITIONAL_ORDER,
            &PlacePositionConditionalOrderArgs {
                asset_id: self.asset_id,
                greater_trigger_order: self
                    .greater
                    .map(|trigger| trigger.args(TriggerDirection::GreaterThan)),
                less_trigger_order: self
                    .less
                    .map(|trigger| trigger.args(TriggerDirection::LessThan)),
                size_base_lots,
                size_percent,
            },
        )
    }
}

/// Triggers to disarm on the order at `conditional_order_index`.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoenixConditionalOrderCancel {
    pub conditional_order_index: u8,
    pub greater: bool,
    pub less: bool,
}

impl PhoenixConditionalOrderCancel {
    pub fn instruction_data(&self) -> Result<Vec<u8>> {
        validate!(
            self.greater || self.less,
            PhoenixCpiError::InvalidPhoenixConditionalOrder
        )?;

        instruction_data(
            ix_discriminator::CANCEL_CONDITIONAL_ORDER,
            &CancelConditionalOrderArgs {
                conditional_order_index: self.conditional_order_index,
                disable_first: self.greater,
                disable_second: self.less,
            },
        )
    }
}

/// Borsh mirror of Phoenix's `Direction`, variant order is the wire tag.
#[derive(AnchorSerialize)]
enum TriggerDirection {
    GreaterThan,
    LessThan,
}

#[derive(AnchorSerialize)]
struct TriggerOrderArgs {
    trigger_direction: TriggerDirection,
    trade_side: PhoenixSide,
    order_kind: PhoenixTriggerKind,
    trigger_price: u64,
    execution_price: u64,
}

#[derive(AnchorSerialize)]
struct PlacePositionConditionalOrderArgs {
    asset_id: u32,
    greater_trigger_order: Option<TriggerOrderArgs>,
    less_trigger_order: Option<TriggerOrderArgs>,
    size_base_lots: Option<u64>,
    size_percent: Option<u8>,
}

#[derive(AnchorSerialize)]
struct CancelConditionalOrderArgs {
    conditional_order_index: u8,
    disable_first: bool,
    disable_second: bool,
}

pub(crate) fn instruction_data<T: AnchorSerialize>(
    discriminator: [u8; 8],
    args: &T,
) -> Result<Vec<u8>> {
    let mut data = discriminator.to_vec();
    args.serialize(&mut data)?;

    Ok(data)
}

/// Fill summary Phoenix returns from every order instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatchingEngineResponse {
    pub price_in_ticks: u64,
    pub order_sequence_number: u64,
    pub num_quote_lots_in: u64,
    pub num_base_lots_in: u64,
    pub num_quote_lots_out: u64,
    pub num_base_lots_out: u64,
    pub num_quote_lots_posted: u64,
    pub num_base_lots_posted: u64,
}

impl MatchingEngineResponse {
    /// Reads the return data of the last CPI, which must come from Phoenix.
    pub fn from_return_data() -> Result<Self> {
        let (program_id, data) =
            get_return_data().ok_or(PhoenixCpiError::PhoenixReturnDataInvalid)?;

        validate!(
            program_id == PHOENIX_PROGRAM_ID,
            PhoenixCpiError::PhoenixReturnDataInvalid
        )?;

        Self::parse(&data)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        validate!(
            data.len() == MATCHING_ENGINE_RESPONSE_LEN,
            PhoenixCpiError::PhoenixReturnDataInvalid
        )?;

        Ok(Self {
            price_in_ticks: read_u64(data, 0),
            order_sequence_number: read_u64(data, 8),
            num_quote_lots_in: read_u64(data, 16),
            num_base_lots_in: read_u64(data, 24),
            num_quote_lots_out: read_u64(data, 32),
            num_base_lots_out: read_u64(data, 40),
            num_quote_lots_posted: read_u64(data, 48),
            num_base_lots_posted: read_u64(data, 56),
        })
    }

    /// Only one side of each pair is non-zero, depending on the order side.
    pub fn base_lots_filled(&self) -> u64 {
        self.num_base_lots_in.saturating_add(self.num_base_lots_out)
    }

    pub fn quote_lots_filled(&self) -> u64 {
        self.num_quote_lots_in
            .saturating_add(self.num_quote_lots_out)
    }

    /// Set only when part of the order rested on the book.
    pub fn order_sequence_number(&self) -> Option<u64> {
        (self.price_in_ticks != 0 || self.order_sequence_number != 0)
            .then_some(self.order_sequence_number)
    }
}

pub fn parse_is_liquidatable(data: &[u8]) -> Result<bool> {
    validate!(
        data.len() == VIEW_MARGIN_RETURN_LEN
            && data[..8] == VIEW_MARGIN_RETURN_MAGIC
            && read_u16(data, 8) == VIEW_MARGIN_RETURN_VERSION,
        PhoenixCpiError::PhoenixReturnDataInvalid
    )?;

    Ok(data[VIEW_MARGIN_IS_LIQUIDATABLE_OFFSET] != 0)
}
