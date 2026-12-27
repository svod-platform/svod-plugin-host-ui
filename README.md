# svod-plugin-host-ui

Open `/api/v1/ui/` to select an active connection. The shell serves one UTF-8 document from the verified plugin process. Embed it with `svod_plugin_sdk::server::handshake_with_ui(package, version, hot_reload, include_str!("../ui/index.html"))`. Inline scripts, styles, translations and images at build time. The 512 KiB limit applies to the whole document. There is no `ui/` directory to install, and the frame cannot fetch external assets. Updating or rolling back the package switches the document and code together.

`PluginHostUi::new(project_css)` injects the product stylesheet. Optionally add `.with_dictionary(svod_plugin_i18n::interface_messages)` to pass platform messages and translations scoped to the current connection and package. Rebuild older interfaces that used `window.svodPluginUi` with the runtime below.

```js
const runtime = window.createPluginRuntime();
const rows = await runtime.query("records", "page", { limit: 20 });
const stop = runtime.events.subscribe("records.changed", 1, hint => refresh(hint.eventId));
addEventListener("pagehide", stop, { once: true });
```

| Call | Scope |
|---|---|
| `query(name, variant, args)` | Registered query on this connection, including internal variants. Returns rows. |
| `command(name, payload)` | Approved command with input and result validation. A timeout does not imply the write failed. |
| `graphql({query, operationName, variables})` | Requires `plugin.ui.graphql` here. Each source is checked independently against the viewer's grants. |
| `jobs.submit(name, variant, args)`, `jobs.cancel(id)` | Queue a published query, or request cancellation of the viewer's job on the same connection revision. |
| `events.subscribe(topic, version, callback)` | Requires `events.subscribe`. Returns an unsubscribe function. Notifications contain `eventId`, `kind` and `origin`, not publication data. Read the current value again. |
| `settings.get()`, `settings.update(revision, values)` | Administrators only. Returns `{revision, values}` or the new revision. Secret fields are excluded and cannot be patched. Reopen after a revision change. |
| `permissions.can(key)` | Check visibility. `plugin.ui.settings` reflects administrator access, not an assignable grant. |
| `navigation.open(connectionId)`, `notifications.show(text)` | Open an authorized catalog entry or show plain text prefixed by the connection ID. No arbitrary URLs or HTML. |
| `theme.subscribe(callback)`, `i18n.translate(key)` | Observe the light/dark preference or read a message. An unknown key returns the key itself. |

The frame has an opaque origin and communicates over a dedicated `MessageChannel`. The shell owns the session, CSRF transport and event stream. The server requires `plugin.ui`, the package's `ui_permissions`, and the operation's permissions. It rejects a changed user or registry revision. The shell discards the frame and subscriptions on logout, revocation or replacement. Do not put credentials in the embedded HTML or return them as business data.

## Build

Rust stable, edition 2024, PostgreSQL, `protoc`. Place `svod-kernel` 0.4 alongside, with `EventRouter`, `svod-plugin-host`, `svod-plugin-rbac`, `svod-plugin-protocol`, and `svod-plugin-sdk` for gRPC v3.

```sh
cargo test --locked
```

Integrating into the application from a sibling directory:

```toml
svod-plugin-host-ui = { version = "0.1", path = "../svod-plugin-host-ui" }
```

## License

Licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for attribution.

Applications built on SVOD may optionally include the attribution **Powered by SVOD**.
