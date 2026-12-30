use anchor_lang::{prelude::*, Accounts};

use crate::{
    utils::{
        consts::{GLOBAL_CONFIG_SIZE, GLOBAL_CONFIG_STATE_SEEDS},
        pda,
    },
    GlobalConfig, KaminoVaultError,
};

pub fn process(ctx: Context<InitGlobalConfig>) -> Result<()> {
    let global_config = &mut ctx.accounts.global_config.load_init()?;
    global_config.init(
        ctx.accounts
            .program_data
            .upgrade_authority_address
            .ok_or(KaminoVaultError::NoUpgradeAuthority)?,
    );

    Ok(())
}

#[derive(Accounts)]
pub struct InitGlobalConfig<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(
        init,
        payer = payer,
        space = 8 + GLOBAL_CONFIG_SIZE,
        seeds = [GLOBAL_CONFIG_STATE_SEEDS],
        bump,
    )]
    pub global_config: AccountLoader<'info, GlobalConfig>,

    #[account(
        address = pda::program_data(),
    )]
    pub program_data: Account<'info, ProgramData>,

    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}
