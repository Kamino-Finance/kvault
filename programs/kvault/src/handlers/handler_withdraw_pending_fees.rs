use std::convert::TryFrom;

use anchor_lang::prelude::*;
use anchor_spl::{
    token::{accessor::amount, Token},
    token_interface::{TokenAccount, TokenInterface},
};
use kamino_lending::Reserve;
use solana_program::sysvar;

use crate::{
    operations::{
        effects::WithdrawPendingFeesEffects,
        klend_operations,
        vault_checks::{post_transfer_withdraw_pending_fees_balance_checks, VaultAndUserBalances},
        vault_operations,
    },
    utils::{consts::CTOKEN_VAULT_SEED, cpi_mem::CpiMemoryLender, token_ops},
    KaminoVaultError, VaultState,
};

pub fn process<'info>(ctx: Context<'info, WithdrawPendingFees<'info>>) -> Result<()> {
    let mut cpi_mem = CpiMemoryLender::build_cpi_memory_lender(
        ctx.accounts.to_account_infos(),
        ctx.remaining_accounts,
    );

    let vault_state = &mut ctx.accounts.vault_state.load_mut()?;
    let clock = Clock::get()?;

    let reserves_iter = vault_operations::common::refresh_allocation_reserve_accounts(
        &mut cpi_mem,
        vault_state,
        ctx.remaining_accounts,
        clock.slot,
    )?;

    let reserve = ctx.accounts.reserve.load()?;
    let bump = vault_state.base_vault_authority_bump;
    let reserve_address = ctx.accounts.reserve.to_account_info().key;

   
    let token_vault_before = ctx.accounts.token_vault.amount;
    let ctoken_vault_before = ctx.accounts.ctoken_vault.amount;
    let admin_ata_before = ctx.accounts.token_ata.amount;
    let reserve_supply_liquidity_before = ctx.accounts.reserve_liquidity_supply.amount;

    let reserve_allocation = vault_state.allocation_for_reserve(reserve_address)?;
    require_keys_eq!(
        reserve_allocation.ctoken_vault,
        ctx.accounts.ctoken_vault.key()
    );

    let withdraw_pending_fees_effects = {
        vault_operations::withdraw_pending_fees(
            vault_state,
            reserve_address,
            &reserve,
            reserves_iter,
            clock.unix_timestamp.try_into().unwrap(),
        )?
    };

    let WithdrawPendingFeesEffects {
        available_to_send_to_user,
        invested_to_disinvest_ctokens,
        invested_liquidity_to_send_to_user,
        invested_liquidity_to_disinvest,
    } = withdraw_pending_fees_effects;

    msg!("WithdrawPendingFeesEffects: available_to_send_to_user={}, invested_to_disinvest_ctokens={}, invested_liquidity_to_send_to_user={}, invested_liquidity_to_disinvest={}",
        available_to_send_to_user,
        invested_to_disinvest_ctokens,
        invested_liquidity_to_send_to_user,
        invested_liquidity_to_disinvest
    );

    drop(reserve);


    if invested_to_disinvest_ctokens > 0 {
        klend_operations::cpi_redeem_reserve_liquidity_from_withdraw_pending_fees(
            &ctx,
            &mut cpi_mem,
            bump as u8,
            invested_to_disinvest_ctokens,
        )?;
    }

    let token_vault_before_transfer = amount(&ctx.accounts.token_vault.to_account_info())?;
    let liquidity_received = token_vault_before_transfer - token_vault_before;

    require!(
        liquidity_received >= invested_liquidity_to_send_to_user,
        KaminoVaultError::NotEnoughLiquidityDisinvestedToSendToUser
    );

   
    token_ops::tokens::transfer_to_token_account(
        &token_ops::tokens::VaultTransferAccounts {
            token_program: ctx.accounts.token_program.to_account_info(),
            token_vault: ctx.accounts.token_vault.to_account_info(),
            token_ata: ctx.accounts.token_ata.to_account_info(),
            token_mint: ctx.accounts.token_mint.to_account_info(),
            base_vault_authority: ctx.accounts.base_vault_authority.to_account_info(),
            vault_state: ctx.accounts.vault_state.to_account_info(),
        },
        u8::try_from(vault_state.base_vault_authority_bump).unwrap(),
        available_to_send_to_user + invested_liquidity_to_send_to_user,
        u8::try_from(vault_state.token_mint_decimals).unwrap(),
    )?;

   
    let token_vault_after = amount(&ctx.accounts.token_vault.to_account_info())?;
    let ctoken_vault_after = amount(&ctx.accounts.ctoken_vault.to_account_info())?;
    let admin_ata_after = amount(&ctx.accounts.token_ata.to_account_info())?;
    let reserve_supply_liquidity_after =
        amount(&ctx.accounts.reserve_liquidity_supply.to_account_info())?;

    post_transfer_withdraw_pending_fees_balance_checks(
        VaultAndUserBalances {
            reserve_supply_liquidity_balance: reserve_supply_liquidity_before,
            vault_token_balance: token_vault_before,
            vault_ctoken_balance: ctoken_vault_before,
            user_token_balance: admin_ata_before,
            user_shares_balance: 0,
        },
        VaultAndUserBalances {
            reserve_supply_liquidity_balance: reserve_supply_liquidity_after,
            vault_token_balance: token_vault_after,
            vault_ctoken_balance: ctoken_vault_after,
            user_token_balance: admin_ata_after,
            user_shares_balance: 0,
        },
        withdraw_pending_fees_effects,
    )?;

    Ok(())
}

#[derive(Accounts)]
pub struct WithdrawPendingFees<'info> {
    #[account(mut)]
    pub vault_admin_authority: Signer<'info>,

    #[account(mut,
        has_one = base_vault_authority,
        has_one = token_vault,
        has_one = token_mint,
        has_one = token_program,
        has_one = vault_admin_authority
    )]
    pub vault_state: AccountLoader<'info, VaultState>,

    /// CHECK: check in logic if there is allocation for this reserve
    #[account(mut,
        constraint = reserve.load()?.liquidity.token_program == token_program.key(),
    )]
    pub reserve: AccountLoader<'info, Reserve>,

    #[account(mut,
        token::token_program = token_program,
    )]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    // Deterministic, PDA
    #[account(mut,
        seeds = [CTOKEN_VAULT_SEED, vault_state.key().as_ref(), reserve.key().as_ref()],
        bump,
        token::authority = base_vault_authority,
        token::token_program = reserve_collateral_token_program,
        constraint = ctoken_vault.mint == reserve.load()?.collateral.mint_pubkey,
    )]
    pub ctoken_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: This authority is stored in the vault state
    #[account(mut)]
    pub base_vault_authority: UncheckedAccount<'info>,

    /// CHECK: the fields of the token account are stored in the vault state
    #[account(mut,
        token::mint = token_mint,
        token::authority = vault_admin_authority,
        token::token_program = token_program,
    )]
    pub token_ata: InterfaceAccount<'info, TokenAccount>,

    /// CHECK: has_one in the vault state
    #[account(mut)]
    pub token_mint: UncheckedAccount<'info>,

    /// CPI accounts
    /// CHECK: The account is checked on CPI calls
    pub lending_market: UncheckedAccount<'info>,
    /// CHECK: The account is checked on CPI calls
    pub lending_market_authority: UncheckedAccount<'info>,
    #[account(mut)]
    pub reserve_liquidity_supply: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: The account is checked on CPI calls
    #[account(mut)]
    pub reserve_collateral_mint: UncheckedAccount<'info>,

    pub klend_program: Program<'info, kamino_lending::program::KaminoLending>,
    pub token_program: Interface<'info, TokenInterface>,
    pub reserve_collateral_token_program: Program<'info, Token>,

    /// CHECK: account constraints checked in account trait
    #[account(address = sysvar::instructions::ID)]
    pub instruction_sysvar_account: UncheckedAccount<'info>,
    // This context (list of accounts) has a lot of remaining accounts,
    // - All reserves entries of this vault
    // - All of the associated lending market accounts
    // They are dynamically sized and ordered and cannot be declared here upfront
}
