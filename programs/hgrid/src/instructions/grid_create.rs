use anchor_lang::prelude::*;
use phoenix_cpi::{
    armed_conditional_order, conditional_orders_address, orderbook_asset_id, trader_address,
    trader_position_entry, OrderPacket, Trader,
};

use crate::{
    constants::{pause, CHILD_MAX_POSITIONS, CONDITIONAL_ORDERS_CAPACITY, OPENING_FEE_BPS},
    error::HgridError,
    events::GridCreated,
    protocol::{flight::*, phoenix::*},
    user_seeds,
    utils::{
        grid_math,
        seeds::{CONFIG, GRID, USER},
    },
    validate, Grid, GridMode, NewGridArgs, ProtocolConfig, UserAccount,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct GridCreateArgs {
    /// Child trader the grid runs on, 1..=100, free in the UserAccount.
    pub child_index: u8,
    /// Collateral moved from the cross trader into the child, in quote lots.
    pub margin_amount: u64,
    pub mode: GridMode,
    pub lower_ticks: u64,
    pub step_ticks: u64,
    pub levels: u16,
    pub size_lots: u64,
    pub start_level: u16,
    /// Worst price of the Long/Short opening IOC; ignored for Neutral.
    pub open_worst_price_ticks: u64,
    pub stop_loss_ticks: u64,
    pub take_profit_ticks: u64,
}

/// Registers the child on first use, funds it from the cross trader, opens a Long/Short position
/// through Flight (no fee) and places the stop, in one instruction.
#[derive(Accounts)]
#[instruction(args: GridCreateArgs)]
pub struct GridCreate<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(seeds = [CONFIG], bump = config.bump)]
    pub config: Account<'info, ProtocolConfig>,
    #[account(
        mut,
        seeds = [USER, user_account.owner.as_ref()],
        bump = user_account.bump,
        constraint = user_account.owner == owner.key() @ HgridError::Unauthorized,
        constraint = UserAccount::is_valid_child_index(args.child_index)
            @ HgridError::InvalidChildIndex,
        constraint = !user_account.is_child_in_use(args.child_index) @ HgridError::ChildInUse
    )]
    pub user_account: Account<'info, UserAccount>,
    #[account(
        init,
        payer = owner,
        space = 8 + Grid::INIT_SPACE,
        seeds = [GRID, user_account.key().as_ref(), &[args.child_index]],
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

impl<'info> GridCreate<'info> {
    pub fn handler(ctx: Context<'info, Self>, args: GridCreateArgs) -> Result<()> {
        let GridCreate {
            owner,
            config,
            user_account,
            grid,
            cross_trader,
            child_trader,
            conditional_orders,
            phoenix,
            market,
            flight,
            system_program,
        } = ctx.accounts;
        let tail = ctx.remaining_accounts;

        // 1. checks
        config.validate_not_paused(pause::NEW_GRIDS)?;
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
        validate!(args.margin_amount > 0, HgridError::InvalidGridParams)?;

        let user_key = user_account.key();
        let child = child_trader.to_account_info();
        let conditional = conditional_orders.to_account_info();

        validate!(
            child.key() == trader_address(&user_key, args.child_index)
                && conditional.key() == conditional_orders_address(&child.key()),
            HgridError::InvalidPhoenixAccount
        )?;

        let global = phoenix.checked_global(tail)?;
        let phoenix_market = market.checked(&global)?;
        let flight_accounts = flight.checked(config)?;
        let asset_id = orderbook_asset_id(&market.orderbook)?;

        let owner_key = user_account.owner;
        let user_bump = user_account.bump;
        let signer_seeds: &[&[&[u8]]] = &[user_seeds!(owner_key, user_bump)];
        let authority = user_account.to_account_info();
        let payer = owner.to_account_info();
        let system = system_program.to_account_info();
        let child_cpi = phoenix.cpi(&authority, &child, tail);

        // 2. child: register (or adopt) on first use, else require it empty
        if !user_account.is_child_registered(args.child_index) {
            if child.data_is_empty() {
                child_cpi.register_trader(
                    &payer,
                    &system,
                    args.child_index,
                    CHILD_MAX_POSITIONS,
                    signer_seeds,
                )?;
            } else {
                Trader::load(&child)?.validate_authority(user_key, args.child_index)?;
            }

            if conditional.data_is_empty() {
                child_cpi.create_conditional_orders_account(
                    &payer,
                    &conditional,
                    &system,
                    CONDITIONAL_ORDERS_CAPACITY,
                    signer_seeds,
                )?;
            }
        }

        let trader = Trader::load(&child)?;
        trader.validate_authority(user_key, args.child_index)?;

        validate!(
            trader.quote_lot_collateral == 0
                && trader_position_entry(&child, asset_id)?.base_lots == 0
                && armed_conditional_order(&conditional)?.is_none(),
            HgridError::ChildNotEmpty
        )?;

        child_cpi.sync_parent_to_child(cross_trader, signer_seeds)?;

        // 3. fund
        phoenix
            .cpi(&authority, cross_trader, tail)
            .transfer_collateral(
                &child,
                &market.perp_asset_map,
                args.margin_amount,
                signer_seeds,
            )?;

        // 4. open (Long/Short), through Flight without a fee (S2); read the fill from the position (S6)
        let mut open_base_lots = 0;
        let mut open_quote_lots = 0;

        if let Some((side, lots)) =
            grid_math::opening(args.mode, args.levels, args.start_level, args.size_lots)
        {
            let packet =
                OrderPacket::ioc(side.into(), args.open_worst_price_ticks, lots, lots, false);

            flight_order(
                &child_cpi,
                &phoenix_market,
                &flight_accounts,
                &flight.hawkeye_program,
                &packet,
                OPENING_FEE_BPS,
                signer_seeds,
            )?;

            let entry = trader_position_entry(&child, asset_id)?;

            validate!(
                entry.base_lots.unsigned_abs() == lots,
                HgridError::OpeningNotFilled
            )?;

            open_base_lots = entry.base_lots;
            open_quote_lots = entry.virtual_quote_lots.unsigned_abs();
        }

        // 5. stops: stored always, placed only on a position (S9)
        let stops_armed = place_stop(
            &child_cpi,
            &phoenix_market,
            &payer,
            &conditional,
            &system,
            args.mode,
            asset_id,
            args.stop_loss_ticks,
            args.take_profit_ticks,
            open_base_lots,
            signer_seeds,
        )?;

        // 6. store
        let (max_long_lots, max_short_lots) =
            grid_math::band(args.mode, args.levels, args.start_level, args.size_lots);
        let fee_bps = config.fee_bps;
        let orderbook = market.orderbook.key();

        grid.set_inner(Grid::new(NewGridArgs {
            user_account: user_key,
            child_index: args.child_index,
            child_trader: child.key(),
            conditional_orders: conditional.key(),
            orderbook,
            asset_id,
            mode: args.mode,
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
            created_at: Clock::get()?.unix_timestamp,
            bump: ctx.bumps.grid,
        }));

        user_account.open_grid(args.child_index)?;

        emit!(GridCreated {
            user: user_key,
            grid: grid.key(),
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
}
