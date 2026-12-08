# Changelog

## 0.2.0

- Upgrade the site preview and publishing engine to Tera 2.4. The bundled theme and the `date` filter remain supported; the Askama admin UI is unchanged.
- Custom themes must declare every overridden block in an ancestor template. Tera 1 silently ignored undeclared overrides; Tera 2 reports an error. Check custom themes and per-site overrides before deploying. See [Upgrading site themes to Tera 2](README.md#upgrading-site-themes-to-tera-2).
