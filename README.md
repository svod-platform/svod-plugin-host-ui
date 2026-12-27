# SVOD Plugin Host UI

A browser shell and restricted runtime for interfaces embedded in SVOD dynamic plugins. Add it when users need a UI for their active connections; the headless [Plugin Host](https://github.com/svod-platform/svod-plugin-host) can run without it.

## Integrate in your product

```toml
svod-plugin-host-ui = { version = "0.1", path = "../svod-plugin-host-ui" }
```

Add to the product's plugin vector after the plugin host:

```rust
Box::new(svod_plugin_host_ui::PluginHostUi::new(include_str!("plugin-theme.css")))
```

The argument is a static CSS string. You can pass `""` if you do not have a project stylesheet. With the optional [i18n](https://github.com/svod-platform/svod-plugin-i18n) plugin available in your product, use `.with_dictionary(svod_plugin_i18n::interface_messages)` for product and package messages.

Open `/api/v1/ui/` in an authenticated product session. The shell lists the active connections that advertise UI documents and for which the viewer has permission.

## Embed a UI in a dynamic plugin

In the plugin's `Handshake` implementation, use [the SDK](https://github.com/svod-platform/svod-plugin-sdk):

```rust
svod_plugin_sdk::server::handshake_with_ui(
    "example",
    env!("CARGO_PKG_VERSION"),
    false,
    include_str!("../ui/index.html"),
)
```

All HTML, scripts, styles and images must be contained in that document (512 KiB maximum). It ships in the compiled binary, not a separate package directory. The host gives it a dedicated message channel; use `window.createPluginRuntime()` for query, command, permissions, theme, event hints and other supported operations. Do not fetch a product URL directly or pass session credentials into the frame.

- [UI authoring and runtime API reference](docs/guide.md)
- [SDK and protocol](https://github.com/svod-platform/svod-plugin-sdk)

## Develop

Use compatible sibling source checkouts for `svod-plugin-host-ui` 0.1, `svod-plugin-host` 0.1, `svod-kernel` 0.4, RBAC 0.1 and the host's transitive path dependencies (SDK, protocol, tracing, Auth and Notifications). See [Cargo.toml](Cargo.toml) and the [host build instructions](https://github.com/svod-platform/svod-plugin-host). Rust stable, edition 2024, PostgreSQL native development libraries and `protoc` are needed.

```sh
cargo test --manifest-path svod-plugin-host-ui/Cargo.toml --locked
```

See the [SVOD workspace setup and dependency map](https://github.com/svod-platform/.github/blob/main/docs/workspace.md) for the full source checkout.

## License

Licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for attribution.

Applications built on SVOD may optionally include the attribution **Powered by SVOD**.
