# svod-plugin-host-ui

Оболочка и мост запросов для iframe динамических плагинов.

`PluginHostUi::new(project_css)` получает CSS от продукта. После подключения `svod-plugin-host` пользователь открывает `/ui/`, выбирает подключение и видит его `ui/index.html`. Скрипт iframe вызывает `window.svodPluginUi.query(name, variant, args)`. Нужны права `plugin.ui` и `queries.execute` на ID подключения.

## Сборка

Rust stable, редакция 2024, PostgreSQL, `protoc`. Рядом с каталогом этого крейта разместите репозитории организации [svod-platform](https://github.com/svod-platform): `svod-kernel` (0.4, ветка `migrate/jiff-diesel-2.4`), `svod-plugin-host`, `svod-plugin-rbac`, `svod-plugin-protocol`, `svod-plugin-sdk`.

```sh
cargo test --locked
```

Подключение в продукте из соседнего каталога:

```toml
svod-plugin-host-ui = { version = "0.1", path = "../svod-plugin-host-ui" }
```
