# svod-plugin-host-ui

Оболочка и мост запросов для iframe динамических плагинов.

`PluginHostUi::new(project_css)` получает CSS от продукта. После подключения `svod-plugin-host` пользователь открывает `/ui/`, выбирает подключение и видит его `ui/index.html`. Скрипт iframe вызывает `window.svodPluginUi.query(name, variant, args)`. Нужны права `plugin.ui` и `queries.execute` на ID подключения.

## Сборка

Rust stable, редакция 2024, PostgreSQL, `protoc`. Разместите рядом `svod-kernel` 0.4 с `EventRouter`, `svod-plugin-host`, `svod-plugin-rbac`, `svod-plugin-protocol` и `svod-plugin-sdk` для gRPC v2.

```sh
cargo test --locked
```

Подключение в продукте из соседнего каталога:

```toml
svod-plugin-host-ui = { version = "0.1", path = "../svod-plugin-host-ui" }
```
