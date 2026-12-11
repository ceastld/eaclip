# Host Bridge codegen

Single source of truth: `host-bridge.idl.yaml`

## Regenerate

```powershell
pwsh ./codegen.ps1
```

Requires [uv](https://docs.astral.sh/uv/) or system Python 3.11+ with PyYAML.

## Outputs

| File | Purpose |
|------|---------|
| `frontend/src/bridge/methods.ts` | TS method name constants |
| `docs/host-bridge-protocol.md` | Method table between HTML markers |
| `host/crates/cliphost-bridge/src/methods.rs` | Rust method constants |

## Add a method

1. Add the method to `host-bridge.idl.yaml` (`id`, `name`, `description`, optional `httpMirror`). Use `backends: [tauri]` for new methods.
2. Implement the handler in the Rust `cliphost-bridge` crate.
3. Run `codegen.ps1`.
4. Call from frontend via `callHost(HostBridgeMethods.YourId, params)`.

`codegen.ps1` validates the Rust router and regenerates the Rust and TypeScript constants. The IDL retains historical backend annotations for compatibility with the existing TypeScript names.
