# Rollback Checkpoints

Known-good commit checkpoints recorded before major deploys so humans or AI agents can quickly revert if needed.

## Checkpoints

| Label | Git Tag | Commit Hash | Description |
|---|---|---|---|
| **Pre-seasons / UX / balance deploy** | `rollback/pre-seasons-ux` | `7f36523d6a1390648f4074820101f97d9ab85aa4` | State of `refactor/main` right **before** committing and deploying the global seasons, per-building recruitment capacity, hybrid economy HUD, tabbed trade drawer, and balance updates (Phase 5 QA & audit baseline). |
| **Pre-refactor production `main`** | `rollback/pre-refactor-main` | `7a470ac2b801d5415c5d9bc8d5f77a709871ea2a` | Previous `main` / `origin/main` commit right before merging `refactor/main` into `main` ("Hide server URL setting in release builds"). |

## How to Revert

### Option 1: Revert back to `7f36523d` (keep history, safest for shared `main`)
```sh
git checkout main
git revert --no-commit 7f36523d6a1390648f4074820101f97d9ab85aa4..HEAD
git commit -m "revert: roll back to rollback/pre-seasons-ux (7f36523d)"
git push origin main
fly deploy
```

### Option 2: Hard reset to `7f36523d` (rewrite branch history)
```sh
git checkout main
git reset --hard 7f36523d6a1390648f4074820101f97d9ab85aa4
git push --force-with-lease origin main
fly deploy
```

### Option 3: Inspect or branch off a checkpoint without changing `main`
```sh
git checkout -b recover-pre-seasons rollback/pre-seasons-ux
```
