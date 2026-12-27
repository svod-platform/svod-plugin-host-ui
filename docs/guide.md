# Author a plugin UI

## A minimal read-only page

Suppose the connection advertises a query with name `records`, variant `list`, no inputs and one string field `label` per row. Save this as `ui/index.html` in the **plugin application** crate and compile it through `handshake_with_ui` as shown in the [README](../README.md).

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Records</title>
<h1>Records</h1>
<button id="refresh" type="button">Refresh</button>
<ul id="results"></ul>
<p id="status" role="status"></p>
<script>
  const runtime = window.createPluginRuntime();
  const status = document.getElementById("status");
  const results = document.getElementById("results");
  async function load() {
    try {
      const rows = await runtime.query("records", "list", {});
      const items = rows.map(row => {
        const li = document.createElement("li");
        li.textContent = row.label;
        return li;
      });
      results.replaceChildren(...items);
      status.textContent = "";
    } catch (error) {
      status.textContent = error.message;
    }
  }
  document.getElementById("refresh").addEventListener("click", load);
  load();
</script>
</html>
```

This example needs a running host, a matching package/query and viewer grants; serving the HTML from a static local web server does not create the message bridge. Escape business values by using DOM text nodes, not `innerHTML`.

## Authorization and lifecycle

Grant `plugin.ui` on the connection and any additional keys declared in `ui_permissions`. The user also needs authorization for the invoked query or command. UI GraphQL additionally needs `plugin.ui.graphql` and a configured GraphQL executor. The browser's `permissions.can` reflects current visibility but is not an authorization decision; the server rechecks the user, connection revision and operation.

The frame cannot load external resources. Its CSP permits inline scripts/styles and data images, disallows arbitrary network calls and forms, and creates a sandbox with an opaque origin. The shell owns the authenticated session; the plugin cannot select a different connection or override the user for a query. This is UI isolation only, not a sandbox for the parent native plugin executable.

The JavaScript bridge limits a frame to eight pending requests and 32 event subscriptions; requests time out after 30 seconds. Treat a timeout as an unknown outcome for a write. Unsubscribe event/theme listeners when their component is removed. Reopen or refresh the shell when a connection changes revision; events are invalidation hints, not the resource's canonical value.

The actual implementations are [bridge.js](../src/bridge.js), [shell.js](../src/shell.js), and [lib.rs](../src/lib.rs). The following reference details the exposed methods and permissions.

## Reference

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
