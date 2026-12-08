# Websites

This is a website management system built to replace a jumble of Wordpress and static site generators.

## Features

- Dynamic management but renders to static pages, intentionally simple but supports all the things I've needed.
- Built in [Rust](https://rust-lang.org)
- Wordpress XML imports
- "Clean up" system for fixing old HTML and importing content
- Stores as [Markdown](https://docs.rs/markdown/latest/markdown/index.html) internally
- [Tera](https://keats.github.io/tera/) (Jinja-ish) templating for website design
- OAuth2/OIDC authentication
- Storage in SQLite but extensible

## Upgrading site themes to Tera 2

The bundled theme already works with Tera 2. Before deploying this upgrade,
preview and render each installed theme, including any per-site overrides.
Check the homepage, a post, a tagged page, and the RSS and Atom feeds.

- If a child overrides a block, an ancestor must declare it. Tera 1 ignored
  unused overrides; Tera 2 rejects the theme. For example, a custom
  `base_template.html` that uses the bundled child templates needs both
  `title` and `content` blocks:

  ```html
  <title>{% block title %}{{ page_title }}{% endblock %}</title>
  <!-- Within the body -->
  {% block content %}{% endblock %}
  ```

- The `date` filter still accepts strftime formats and timezone names.
  Other helpers moved out of the core engine, and macro and undefined-value
  handling changed. See the [Tera 2 migration guide](https://github.com/Keats/tera2/blob/master/MIGRATION.md)
  if your theme uses those features.

This change only affects site themes; the admin UI uses Askama.

## Why the name?

Couldn't think of a better one, will likely rename it one day!

## Thanks

Favicon - editor by FAUZUL KABIR from [Noun Project](https://thenounproject.com/browse/icons/term/editor/) (CC BY 3.0)
