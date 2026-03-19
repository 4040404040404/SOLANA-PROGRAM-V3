import { PublicKey } from "@solana/web3.js";

// Seeds must match constants.rs exactly
const SEED_PROTOCOL_CONFIG  = Buffer.from("protocol_config");
const SEED_VAULT_AUTHORITY  = Buffer.from("vault_authority");
const SEED_LIQUIDITY_POOL   = Buffer.from("liquidity_pool");
const SEED_POOL_STATE       = Buffer.from("pool_state");
const SEED_POSITION         = Buffer.from("position");
const SEED_POSITION_VAULT   = Buffer.from("position_vault");

export function findProtocolConfigPda(programId: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_PROTOCOL_CONFIG],
    programId
  );
}

export function findVaultAuthorityPda(programId: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_VAULT_AUTHORITY],
    programId
  );
}

export function findLiquidityPoolPda(
  collateralMint: PublicKey,
  programId: PublicKey
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_LIQUIDITY_POOL, collateralMint.toBuffer()],
    programId
  );
}

export function findPoolStatePda(
  collateralMint: PublicKey,
  programId: PublicKey
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_POOL_STATE, collateralMint.toBuffer()],
    programId
  );
}

export function findPositionPda(
  owner: PublicKey,
  targetMint: PublicKey,
  programId: PublicKey
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_POSITION, owner.toBuffer(), targetMint.toBuffer()],
    programId
  );
}

export function findPositionVaultPda(
  owner: PublicKey,
  targetMint: PublicKey,
  programId: PublicKey
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [SEED_POSITION_VAULT, owner.toBuffer(), targetMint.toBuffer()],
    programId
  );
}
