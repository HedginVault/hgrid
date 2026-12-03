use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order, conditional_orders_address, orderbook_asset_id, trader_address,
    trader_position_entry, OrderPacket, Trader,
};

use super::{common::*, stops::place_stop};
use crate::{
    constants::*,
    error::HgridError,
    events::GridCreated,
    grid_math,
    state::*,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CreateGridArgs {
    pub child_index: u8,
    pub margin_amount: u64,
    pub mode: GridMode,
    pub lower_ticks: u64,
    pub step_ticks: u64,
    pub levels: u16,
    pub size_lots: u64,
    pub start_level: u16,
    pub open_worst_price_ticks: u64,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
}

#[derive(Accounts)]
#[instruction(args: CreateGridArgs)]
pub struct CreateGrid<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(
        mut,
        seeds = [USER_SEED, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized,
        constraint = (MIN_CHILD_INDEX..=MAX_CHILD_INDEX).contains(&args.child_index)
            @ HgridError::InvalidChildIndex,
        constraint = user_account.children_in_use & child_bit(args.child_index) == 0
            @ HgridError::ChildInUse
    )]
    pub user_account: Account<'info, UserAccount>,
    #[account(
        init,
        payer = owner,
        space = 8 + Grid::INIT_SPACE,
        seeds = [GRID_SEED, user_account.key().as_ref(), &[args.child_index]],
        bump
    )]
    pub grid: Account<'info, Grid>,
    /// CHECK: the cross trader
    #[account(mut, address = user_account.cross_trader @ HgridError::InvalidPhoenixAccount)]
    pub cross_trader: UncheckedAccount<'info>,
    /// CHECK: the child trader PDA, checked in the handler
    #[account(mut)]
    pub child_trader: UncheckedAccount<'info>,
    /// CHECK: the child's conditional-orders PDA, checked in the handler
    #[account(mut)]
    pub conditional_orders: UncheckedAccount<'info>,
    pub phoenix: PhoenixAccounts<'info>,
    pub market: MarketAccounts<'info>,
    pub flight: FlightAccountsGroup<'info>,
    pub system_program: Program<'info, System>,
}

pub fn handle_create_grid<'info>(
    ctx: Context<'info, CreateGrid<'info>>,
    args: CreateGridArgs,
) -> Result<()> {
    let a = &ctx.accounts;
    let tail = ctx.remaining_accounts;

    // 1. checks
    require!(
        !a.config.is_paused(pause::NEW_GRIDS),
        HgridError::Paused
    );
    grid_math::validate_params(
        args.levels,
        args.lower_ticks,
        args.step_ticks,
        args.size_lots,
        args.start_level,
    )?;
    grid_math::validate_stops(
        args.mode,
        args.stop_loss_ticks,
        args.take_profit_ticks,
        args.lower_ticks,
        args.step_ticks,
        args.levels,
    )?;
    require!(args.margin_amount > 0, HgridError::InvalidGridParams);

    let user_key = a.user_account.key();
    let child = a.child_trader.to_account_info();
    let conditional = a.conditional_orders.to_account_info();
    require!(
        child.key() == trader_address(&user_key, args.child_index)
            && conditional.key() == conditional_orders_address(&child.key()),
        HgridError::InvalidPhoenixAccount
    );
    let global = a.phoenix.checked_global(tail)?;
    let market = a.market.checked(&global)?;
    let flight = a.flight.checked(&a.config)?;
    let asset_id = orderbook_asset_id(&a.market.orderbook)?;

    let user = &a.user_account;
    let bump = [user.bump];
    let seeds: &[&[&[u8]]] = &[&[USER_SEED, user.owner.as_ref(), &bump]];
    let authority = user.to_account_info();
    let owner = a.owner.to_account_info();
    let system = a.system_program.to_account_info();
    let child_cpi = a.phoenix.cpi(&authority, &child, tail);

    // 2. child: register (or adopt) on first use, else require it empty
    let bit = child_bit(args.child_index);
    if user.children_registered & bit == 0 {
        if child.data_is_empty() {
            child_cpi.register_trader(
                &owner,
                &system,
                args.child_index,
                CHILD_MAX_POSITIONS,
                seeds,
            )?;
        } else {
            Trader::load(&child)?.validate_authority(user_key, args.child_index)?;
        }
        if conditional.data_is_empty() {
            child_cpi.create_conditional_orders_account(
                &owner,
                &conditional,
                &system,
                CONDITIONAL_ORDERS_CAPACITY,
                seeds,
            )?;
        }
    }
    let trader = Trader::load(&child)?;
    trader.validate_authority(user_key, args.child_index)?;
    require!(
        trader.quote_lot_collateral == 0
            && trader_position_entry(&child, asset_id)?.base_lots == 0
            && armed_conditional_order(&conditional)?.is_none(),
        HgridError::ChildNotEmpty
    );
    child_cpi.sync_parent_to_child(&a.cross_trader, seeds)?;

    // 3. fund
    a.phoenix
        .cpi(&authority, &a.cross_trader, tail)
        .transfer_collateral(&child, &a.market.perp_asset_map, args.margin_amount, seeds)?;

    // 5. open (Long/Short), through Flight without a fee (S2); read the fill from the position (S6)
    let mut open_base_lots = 0;
    let mut open_quote_lots = 0;
    if let Some((side, lots)) =
        grid_math::opening(args.mode, args.levels, args.start_level, args.size_lots)
    {
        let packet = OrderPacket::ioc(side.into(), args.open_worst_price_ticks, lots, lots, false);
        flight_order(
            &child_cpi,
            &market,
            &flight,
            &a.flight.hawkeye_program,
            &packet,
            OPENING_FEE_BPS,
            seeds,
        )?;
        let entry = trader_position_entry(&child, asset_id)?;
        require!(
            entry.base_lots.unsigned_abs() == lots,
            HgridError::OpeningNotFilled
        );
        open_base_lots = entry.base_lots;
        open_quote_lots = entry.virtual_quote_lots.unsigned_abs();
    }

    // 6. stops: stored always, placed only on a position (S9)
    let stops_armed = place_stop(
        &child_cpi,
        &market,
        &owner,
        &conditional,
        &system,
        args.mode,
        asset_id,
        args.stop_loss_ticks,
        args.take_profit_ticks,
        open_base_lots,
        seeds,
    )?;

    // 4. store
    let (max_long_lots, max_short_lots) =
        grid_math::band(args.mode, args.levels, args.start_level, args.size_lots);
    let fee_bps = a.config.fee_bps;
    let orderbook = a.market.orderbook.key();
    let grid_key = a.grid.key();
    let grid = Grid {
        user_account: user_key,
        child_index: args.child_index,
        child_trader: child.key(),
        conditional_orders: conditional.key(),
        orderbook,
        asset_id,
        mode: args.mode,
        status: GridStatus::Running,
        lower_ticks: args.lower_ticks,
        step_ticks: args.step_ticks,
        levels: args.levels,
        size_lots: args.size_lots,
        start_level: args.start_level,
        max_long_lots,
        max_short_lots,
        fee_bps,
        margin_quote_lots: args.margin_amount,
        open_base_lots,
        open_quote_lots,
        stop_loss_ticks: args.stop_loss_ticks,
        take_profit_ticks: args.take_profit_ticks,
        halt_reason: HaltReason::None,
        created_at: Clock::get()?.unix_timestamp,
        bump: ctx.bumps.grid,
    };
    ctx.accounts.grid.set_inner(grid);

    let user = &mut ctx.accounts.user_account;
    user.children_registered |= bit;
    user.children_in_use |= bit;
    user.open_grids = user
        .open_grids
        .checked_add(1)
        .ok_or(HgridError::MathOverflow)?;

    emit!(GridCreated {
        user: user_key,
        grid: grid_key,
        child_index: args.child_index,
        orderbook,
        mode: args.mode,
        levels: args.levels,
        size_lots: args.size_lots,
        fee_bps,
        open_base_lots,
        open_quote_lots,
        stops_armed,
    });
    Ok(())
}
