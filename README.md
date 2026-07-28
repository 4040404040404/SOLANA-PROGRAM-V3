# Leveraged Position Protocol

A production-ready Solana lending and leveraged position protocol built with Anchor. Users deposit collateral, borrow against it, and hold leveraged long positions on any SPL token. Swaps route through Jupiter (Flash-Fill pattern). Collateral is priced via Pyth pull oracle.

---

## Architecture

```
User
 │
 ▼
Position Manager Program (this repo)
 ├── Lending Layer       — deposit, borrow, repay, collateral enforcement
 ├── Position State      — PDA per (user, target_mint)
 ├── Pyth Oracle         — PriceUpdateV2 for health factor & liquidation
 └── Jupiter (Flash-Fill)— swap in same atomic transaction, NOT via CPI
      ↑
      jupiter-cpi was archived Nov 2025 — Flash-Fill is the correct pattern
```

### Transaction Flow — Open Position

```
ix0: ComputeBudgetProgram.setComputeUnitLimit
ix1: ComputeBudgetProgram.setComputeUnitPrice
ix2: Pyth receiver — post price update proof (creates PriceUpdateV2 account)
ix3: open_position  — deposits collateral, issues borrow, records Position PDA
ix4: Jupiter swap   — swaps collateral+borrow → target token → positionVault
ix5: record_swap_output — reads vault balance (vault delta), finalizes position
ix6: Pyth receiver — close PriceUpdateV2 account (reclaim rent)
```

### Transaction Flow — Close Position

```
ix2: Pyth post price update
ix3: Jupiter swap — target token → collateral → liquidityPool
ix4: close_position — repays borrow, distributes proceeds, closes Position PDA
```

---

## Repository Structure

```
leveraged-position-protocol/
├── programs/
│   └── leveraged-position/
│       └── src/
│           ├── lib.rs              — program entrypoint, instruction dispatch
│           ├── constants.rs        — seeds, feed IDs, protocol limits
│           ├── errors.rs           — 30+ typed error codes
│           ├── state.rs            — ProtocolConfig, PoolState, Position accounts
│           ├── math.rs             — price scaling, health factor, fee math
│           ├── events.rs           — on-chain events for indexing
│           └── instructions/
│               ├── initialize.rs   — initialize_protocol
│               ├── admin.rs        — update_config, set_paused
│               ├── create_token.rs — create_token, mint_token
│               ├── liquidity.rs    — deposit_liquidity, withdraw_liquidity
│               ├── position.rs     — open_position, record_swap_output, close_position
│               ├── harvest.rs      — harvest_surplus, update_harvest_config
│               └── liquidation.rs  — liquidate_position
├── app/
│   ├── src/
│   │   ├── types/index.ts          — all TypeScript types
│   │   ├── utils/
│   │   │   ├── pdas.ts             — PDA derivation helpers
│   │   │   ├── jupiter.ts          — quote + swap instruction fetcher
│   │   │   └── pyth.ts             — Hermes client + price validation
│   │   └── instructions/
│   │       ├── createToken.ts      — token mint & ATA creation helpers
│   │       ├── openPosition.ts     — full open position tx builder
│   │       ├── closePosition.ts    — full close position tx builder
│   │       └── harvestSurplus.ts   — surplus harvest tx builder
│   └── scripts/
│       ├── createToken.ts          — devnet CLI token creator tool
│       └── keeper.ts               — production liquidation keeper bot
├── tests/
│   ├── leveraged-position.ts       — integration tests (localnet)
│   └── create-token.ts             — create/mint token instruction tests
├── .github/workflows/ci.yml        — CI: build, lint, test
├── Anchor.toml
├── Cargo.toml
├── package.json
├── tsconfig.json
└── .env.example
```

---

## Prerequisites

| Tool | Version | Install |
|------|---------|---------|
| Rust | stable | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh` |
| Solana CLI | 1.18.26 | `sh -c "$(curl -sSfL https://release.solana.com/v1.18.26/install)"` |
| Anchor CLI | 0.31.1 | `npm install -g @coral-xyz/anchor-cli@0.31.1` |
| Node.js | ≥ 20 | [nodejs.org](https://nodejs.org) |
| Yarn / npm | any | bundled with Node |

---

## Local Development

### 1. Clone and install

```bash
git clone https://github.com/YOUR_ORG/leveraged-position-protocol.git
cd leveraged-position-protocol
npm install
```

### 2. Build the program

```bash
anchor build
```

This compiles the Rust program and generates:
- `target/deploy/leveraged_position.so` — the compiled BPF binary
- `target/idl/leveraged_position.json` — the Anchor IDL (used by TypeScript clients)
- `target/types/leveraged_position.ts` — auto-generated TypeScript types

### 3. Run tests on localnet

```bash
anchor test
```

This starts a local validator, deploys the program, and runs all tests in `tests/`.

### 4. Run tests manually (if validator already running)

```bash
solana-test-validator --reset &
sleep 5
anchor test --skip-local-validator
```

---

## Devnet Deployment

### 1. Configure your wallet

```bash
# Generate a new keypair (or use existing)
solana-keygen new --outfile ~/.config/solana/id.json

# Set provider to devnet
solana config set --url devnet

# Airdrop SOL for deployment fees
solana airdrop 4
```

### 2. Build and deploy

```bash
anchor build
anchor deploy --provider.cluster devnet
```

After deployment, copy the program ID from the output:

```
Deploying workspace: https://api.devnet.solana.com
Upgrade authority: ~/.config/solana/id.json
Deploying program "leveraged_position"...
Program Id: <YOUR_PROGRAM_ID>
```

### 3. Update Anchor.toml and declare_id!

In `Anchor.toml`:
```toml
[programs.devnet]
leveraged_position = "<YOUR_PROGRAM_ID>"
```

In `programs/leveraged-position/src/lib.rs`:
```rust
declare_id!("<YOUR_PROGRAM_ID>");
```

Rebuild after updating:
```bash
anchor build
anchor deploy --provider.cluster devnet
```

### 4. Initialize the protocol

```typescript
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import { AnchorProvider, Program, Wallet } from "@coral-xyz/anchor";
import idl from "./target/idl/leveraged_position.json";
import {
  findProtocolConfigPda,
  findVaultAuthorityPda,
  findLiquidityPoolPda,
  findPoolStatePda,
} from "./app/src/utils/pdas";

const PROGRAM_ID     = new PublicKey("<YOUR_PROGRAM_ID>");
const COLLATERAL_MINT = new PublicKey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

const connection = new Connection("https://api.devnet.solana.com", "confirmed");
const admin      = Keypair.fromSecretKey(/* your keypair bytes */);
const provider   = new AnchorProvider(connection, new Wallet(admin), {});
const program    = new Program(idl as any, PROGRAM_ID, provider);

const [protocolConfig] = findProtocolConfigPda(PROGRAM_ID);
const [vaultAuthority] = findVaultAuthorityPda(PROGRAM_ID);
const [liquidityPool]  = findLiquidityPoolPda(COLLATERAL_MINT, PROGRAM_ID);
const [poolState]      = findPoolStatePda(COLLATERAL_MINT, PROGRAM_ID);

await program.methods
  .initializeProtocol({
    collateralRatioBps:      12500,  // 125%
    liquidationThresholdBps: 11000,  // 110%
    liquidationBonusBps:     500,    // 5%
    protocolFeeBps:          30,     // 0.3%
    maxLeverageBps:          50000,  // 5x
    feeRecipient:            admin.publicKey,
  })
  .accountsStrict({
    protocolConfig,
    poolState,
    liquidityPool,
    vaultAuthority,
    collateralMint: COLLATERAL_MINT,
    admin:          admin.publicKey,
    systemProgram:  SystemProgram.programId,
    tokenProgram:   TOKEN_PROGRAM_ID,
    rent:           SYSVAR_RENT_PUBKEY,
  })
  .rpc({ commitment: "confirmed" });

console.log("Protocol initialized at:", protocolConfig.toString());
```

---

## Mainnet Deployment

### Pre-deployment checklist

- [ ] All tests passing on localnet and devnet
- [ ] Program audited by a third party (OtterSec, Sec3, Certora)
- [ ] Multisig set as admin (Squads protocol recommended)
- [ ] Upgrade authority transferred to multisig
- [ ] Pyth feed IDs verified on `https://pyth.network/developers/price-feed-ids`
- [ ] Jupiter API key obtained from `https://portal.jup.ag`
- [ ] Paid RPC endpoint configured (Helius / QuickNode)
- [ ] `declare_id!` updated to mainnet program ID
- [ ] Keeper bot wallet funded with SOL for transaction fees

### Deploy to mainnet

```bash
# Set provider to mainnet
solana config set --url mainnet-beta

# Fund deploy wallet (needs ~3-5 SOL)
# Transfer SOL manually — no airdrop on mainnet

anchor build
anchor deploy --provider.cluster mainnet
```

### Set upgrade authority to multisig (Squads)

```bash
solana program set-upgrade-authority <PROGRAM_ID> \
  --new-upgrade-authority <SQUADS_MULTISIG_ADDRESS> \
  --keypair ~/.config/solana/id.json
```

---

## Running the Keeper Bot

### 1. Configure environment

```bash
cp .env.example .env
# Edit .env with your values
```

### 2. Create a dedicated keeper wallet

```bash
solana-keygen new --outfile keeper-wallet.json
# Fund with 0.5+ SOL for transaction fees
```

### 3. Start the keeper bot

```bash
npm run keeper
```

The keeper bot:
- Polls all Position accounts every `POLL_INTERVAL_MS` (default 10s)
- Streams real-time prices from Hermes via SSE
- Automatically liquidates positions with health factor < 10,000 (100%)
- Sorts candidates by worst health factor first
- Reconnects automatically on SSE disconnection
- Logs all actions with timestamps

### 4. Run as a system service (Linux)

Create `/etc/systemd/system/keeper.service`:

```ini
[Unit]
Description=Leveraged Position Protocol Keeper Bot
After=network.target

[Service]
Type=simple
User=ubuntu
WorkingDirectory=/home/ubuntu/leveraged-position-protocol
ExecStart=/usr/bin/node -r ts-node/register app/scripts/keeper.ts
Restart=always
RestartSec=10
EnvironmentFile=/home/ubuntu/leveraged-position-protocol/.env
StandardOutput=append:/var/log/keeper.log
StandardError=append:/var/log/keeper-error.log

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable keeper
sudo systemctl start keeper
sudo journalctl -u keeper -f   # tail logs
```

---

## Key Design Decisions

### Why Flash-Fill, not CPI?

The `jupiter-cpi` crate was **archived by jup-ag on November 14, 2025** and is no longer maintained. The Flash-Fill pattern (Jupiter swap as a separate instruction in the same atomic transaction) is now the correct integration approach. It also has better route quality since it can use Address Lookup Tables, which CPI cannot.

### Why record_swap_output is a separate instruction

The swap output is read via **vault delta** (balance before vs after) rather than trusting any returned value. This is the only Token-2022-safe method since transfer fees can reduce received amounts. Separating it into its own instruction makes the accounting explicit and auditable.

### Why positions require a minimum hold period

Setting `MIN_HOLD_SLOTS = 2` prevents same-block open+close exploits. Without this, an attacker could use a flash loan to open and immediately close a position, exploiting Pyth price selection within the staleness window. This mirrors the best practice from Pyth's official documentation.

### Pyth confidence interval enforcement

Prices with `conf/price > 1%` (100 bps) are rejected. During high volatility, Pyth publishes wide confidence intervals indicating uncertainty. Using such prices for liquidation or collateral valuation is dangerous and can be exploited.

---

## Error Reference

| Code | Name | Cause |
|------|------|-------|
| 6000 | `ProtocolPaused` | Admin paused the protocol |
| 6001 | `Unauthorized` | Caller is not the admin |
| 6004 | `LeverageTooHigh` | Leverage exceeds max (10x) |
| 6006 | `InsufficientCollateral` | Collateral ratio not met |
| 6007 | `InsufficientPoolLiquidity` | Not enough liquidity to borrow |
| 6010 | `PositionHealthy` | Cannot liquidate a healthy position |
| 6014 | `SwapOutputNotRecorded` | record_swap_output not called yet |
| 6016 | `StalePriceError` | Pyth price older than 30s |
| 6017 | `PriceConfidenceTooWide` | Oracle confidence > 1% |
| 6020 | `SlippageExceeded` | Received less than minimum_amount_out |
| 6024 | `MathOverflow` | Integer overflow in calculation |
| 6027 | `InvalidCollateralRatio` | Ratio must be > liquidation threshold |

---

## Security Considerations

1. **Oracle manipulation** — always use `Account<'info, PriceUpdateV2>` (never `UncheckedAccount`) so Anchor validates Pyth program ownership automatically.
2. **Same-block exploitation** — `MIN_HOLD_SLOTS = 2` prevents flash-loan open+close round trips.
3. **Confidence interval** — prices with wide confidence are rejected to prevent exploitation during volatility.
4. **Integer overflow** — all arithmetic uses `checked_add`, `checked_mul`, `checked_sub`, `checked_div` with explicit error propagation.
5. **Protocol pause** — admin can halt all new positions immediately in an emergency.
6. **Upgrade authority** — transfer to a multisig (Squads) before mainnet launch.

---

## Creating & Minting Tokens (Devnet CLI & Anchor On-Chain Instruction)

The protocol program includes on-chain Anchor instructions (`create_token`, `create_token_pair`, and `mint_token`) for initializing new SPL Token mints, creating Associated Token Accounts (ATAs), and minting initial or additional token supply.

### On-Chain Anchor Instructions

```rust
// Create a single token mint + ATA + initial mint
pub fn create_token(
    ctx: Context<CreateToken>,
    params: CreateTokenParams,
) -> Result<()>

// Create a token pair (e.g., Target Long Token + Collateral Token) in a single atomic tx
pub fn create_token_pair(
    ctx: Context<CreateTokenPair>,
    params: CreateTokenPairParams,
) -> Result<()>
```

- **`decimals` / `decimals_a` / `decimals_b`** (`u8`): Decimals for the token mint (e.g. `9` for SOL-like target tokens, `6` for USDC-like collateral tokens).
- **`initial_supply` / `initial_supply_a` / `initial_supply_b`** (`u64`): Atomic units of tokens minted directly to the recipient's Associated Token Account during initialization.

### Using the Devnet CLI Tool

You can create an SPL Token or a complete Token Pair on Solana **Devnet** directly using the built-in CLI script. The script automatically requests a devnet SOL airdrop if your wallet balance is low:

```bash
# Default: creates a complete Token Pair (Target 9-dec token + Collateral 6-dec token) on Devnet
npm run create-token

# Create only a single token mint
CREATE_PAIR=false TOKEN_DECIMALS=9 INITIAL_SUPPLY=1000000000000 npm run create-token

# Customize pair decimals and initial supplies via environment variables
TOKEN_DECIMALS_A=9 INITIAL_SUPPLY_A=5000000000000 TOKEN_DECIMALS_B=6 INITIAL_SUPPLY_B=10000000000 npm run create-token
```

---

## License

MIT
