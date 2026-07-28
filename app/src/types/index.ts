import { PublicKey } from "@solana/web3.js";
import BN from "bn.js";

// ─────────────────────────────────────────────────────────────────────────────
// Protocol Config
// ─────────────────────────────────────────────────────────────────────────────
export interface ProtocolConfig {
  admin: PublicKey;
  collateralRatioBps: number;
  liquidationThresholdBps: number;
  liquidationBonusBps: number;
  protocolFeeBps: number;
  maxLeverageBps: number;
  feeRecipient: PublicKey;
  paused: boolean;
  bump: number;
}

// ─────────────────────────────────────────────────────────────────────────────
// Pool State
// ─────────────────────────────────────────────────────────────────────────────
export interface PoolState {
  mint: PublicKey;
  totalDeposits: BN;
  totalBorrows: BN;
  accumulatedFees: BN;
  bump: number;
}

// ─────────────────────────────────────────────────────────────────────────────
// Position
// ─────────────────────────────────────────────────────────────────────────────
export interface Position {
  owner: PublicKey;
  collateralMint: PublicKey;
  collateralAmount: BN;
  borrowAmount: BN;
  targetMint: PublicKey;
  targetTokenAmount: BN;
  entryPrice: BN;
  entryPriceExpo: number;
  leverageBps: number;
  openedAtSlot: BN;
  openedAt: BN;
  swapRecorded: boolean;
  surplusThresholdBps: number;
  safetyBufferBps: number;
  totalHarvestedUsdc: BN;
  lastHarvestSlot: BN;
  bump: number;
}

// ─────────────────────────────────────────────────────────────────────────────
// Instruction Params
// ─────────────────────────────────────────────────────────────────────────────
export interface InitializeProtocolParams {
  collateralRatioBps: number;
  liquidationThresholdBps: number;
  liquidationBonusBps: number;
  protocolFeeBps: number;
  maxLeverageBps: number;
  feeRecipient: PublicKey;
}

export interface OpenPositionParams {
  collateralAmount: BN;
  leverageBps: number;
  collateralFeedId: string;
  collateralDecimals: number;
}

export interface ClosePositionParams {
  minimumCollateralOut: BN;
}

export interface LiquidatePositionParams {
  minimumCollateralOut: BN;
  targetFeedId: string;
  targetDecimals: number;
}

export interface CreateTokenParams {
  decimals: number;
  initialSupply: BN;
}

export interface CreateTokenPairParams {
  decimalsA: number;
  initialSupplyA: BN;
  decimalsB: number;
  initialSupplyB: BN;
}

export interface MintTokenParams {
  amount: BN;
}

// ─────────────────────────────────────────────────────────────────────────────
// Jupiter
// ─────────────────────────────────────────────────────────────────────────────
export interface JupiterQuoteResponse {
  inputMint: string;
  inAmount: string;
  outputMint: string;
  outAmount: string;
  otherAmountThreshold: string;
  swapMode: string;
  slippageBps: number;
  priceImpactPct: string;
  routePlan: RoutePlanStep[];
  contextSlot: number;
  timeTaken: number;
}

export interface RoutePlanStep {
  swapInfo: {
    ammKey: string;
    label: string;
    inputMint: string;
    outputMint: string;
    inAmount: string;
    outAmount: string;
  };
  percent: number;
}

export interface JupiterSwapInstructions {
  tokenLedgerInstruction: SerializedInstruction | null;
  computeBudgetInstructions: SerializedInstruction[];
  setupInstructions: SerializedInstruction[];
  swapInstruction: SerializedInstruction;
  cleanupInstruction: SerializedInstruction | null;
  addressLookupTableAddresses: string[];
}

export interface SerializedInstruction {
  programId: string;
  accounts: {
    pubkey: string;
    isSigner: boolean;
    isWritable: boolean;
  }[];
  data: string;
}

// ─────────────────────────────────────────────────────────────────────────────
// Keeper Bot
// ─────────────────────────────────────────────────────────────────────────────
export interface KeeperConfig {
  rpcUrl: string;
  wsUrl: string;
  walletPath: string;
  programId: string;
  pollIntervalMs: number;
  priorityFeeMicroLamports: number;
  jupiterApiKey: string;
  hermesUrl: string;
}

export interface LiquidationCandidate {
  positionPda: PublicKey;
  position: Position;
  healthFactor: bigint;
  currentPrice: PythPrice;
}

export interface PythPrice {
  price: bigint;
  conf: bigint;
  expo: number;
  publishTime: number;
}
