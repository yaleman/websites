use crate::bundled_site_templates_roots;
use crate::constants::REQUIRED_TEMPLATES;
use crate::errors::SiteError;
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Component, Path};
use tera::Tera;
use tokio::fs;
use tracing::error;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemplateOrigin {
    Override,
    Theme,
    Default,
    Draft,
}

impl TemplateOrigin {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Override => "site override",
            Self::Theme => "shared theme",
            Self::Default => "default template",
            Self::Draft => "unsaved draft",
        }
    }
}

pub(crate) struct TemplateSource {
    pub(crate) text: String,
    pub(crate) origin: TemplateOrigin,
}

fn safe_template_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("html" | "xml" | "tera")
    ) && path.components().all(|component| {
        matches!(
            component, Component::Normal(name) if !name.to_string_lossy().starts_with('.')
        )
    })
}

async fn read_template_file(root: &Path, name: &Path) -> io::Result<String> {
    if !safe_template_path(name) {
        return Err(ErrorKind::NotFound.into());
    }
    let root = fs::canonicalize(root).await?;
    let path = fs::canonicalize(root.join(name)).await?;
    if !path.strip_prefix(root).is_ok_and(safe_template_path)
        || !fs::metadata(&path).await?.is_file()
    {
        return Err(ErrorKind::NotFound.into());
    }
    fs::read_to_string(path).await
}

pub(crate) async fn resolve_template_source(
    template_root: &Path,
    override_root: &Path,
    name: &str,
) -> io::Result<TemplateSource> {
    let name = Path::new(name);
    let bundled_roots = bundled_site_templates_roots();
    let mut candidates = vec![
        (override_root.to_path_buf(), TemplateOrigin::Override),
        (template_root.to_path_buf(), TemplateOrigin::Theme),
    ];
    if let Some(theme_name) = template_root.file_name() {
        candidates.extend(
            bundled_roots
                .iter()
                .map(|root| (root.join(theme_name), TemplateOrigin::Theme)),
        );
    }
    candidates.push((
        template_root
            .parent()
            .unwrap_or(template_root)
            .join("default"),
        TemplateOrigin::Default,
    ));
    candidates.extend(
        bundled_roots
            .iter()
            .map(|root| (root.join("default"), TemplateOrigin::Default)),
    );

    let mut last_error = io::Error::from(ErrorKind::NotFound);
    for (root, origin) in candidates {
        match read_template_file(&root, name).await {
            Ok(text) => return Ok(TemplateSource { text, origin }),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

struct TemplateSetError {
    error: SiteError,
    // Tera names sources by their logical names. Keep override provenance separately.
    origins: Vec<(String, TemplateOrigin)>,
}

impl From<SiteError> for TemplateSetError {
    fn from(error: SiteError) -> Self {
        Self {
            error,
            origins: Vec::new(),
        }
    }
}

pub(crate) struct TemplateDiagnostic {
    pub(crate) details: String,
    pub(crate) overrides: Vec<(String, &'static str)>,
}

pub(crate) async fn validate_template_draft(
    template_root: &Path,
    override_root: &Path,
    name: &str,
    draft: &str,
) -> Result<(), TemplateDiagnostic> {
    if draft.trim().is_empty() {
        return Err(TemplateDiagnostic {
            details: format!("{name}: Template source cannot be empty."),
            overrides: Vec::new(),
        });
    }

    compile_site_templates(template_root, override_root, Some((name, draft)))
        .await
        .map(|_| ())
        .map_err(|failure| TemplateDiagnostic {
            details: failure.error.to_string(),
            overrides: failure
                .origins
                .into_iter()
                .map(|(name, origin)| (name, origin.label()))
                .collect(),
        })
}

pub(crate) async fn load_site_templates(
    template_root: &Path,
    override_root: &Path,
) -> Result<Tera, SiteError> {
    compile_site_templates(template_root, override_root, None)
        .await
        .map_err(|failure| {
            error!(error=?failure.error, "Failed to load site templates");
            failure.error
        })
}

async fn compile_site_templates(
    template_root: &Path,
    override_root: &Path,
    draft: Option<(&str, &str)>,
) -> Result<Tera, TemplateSetError> {
    let mut tera = Tera::default();
    tera.autoescape_on(Vec::<&str>::new());
    tera.register_filter("date", tera_contrib::dates::date);

    let mut templates = BTreeMap::new();
    for &name in REQUIRED_TEMPLATES.iter().chain(&["base_template.html"]) {
        let source = match draft {
            Some((file, text)) if file == name => TemplateSource {
                text: text.to_string(),
                origin: TemplateOrigin::Draft,
            },
            _ => resolve_template_source(template_root, override_root, name)
                .await
                .map_err(|error| SiteError::internal(format!("Could not load {name}: {error}")))?,
        };
        templates.insert(name.to_string(), source);
    }

    // glob normalizes a leading "./"; use the same absolute root for relative names.
    if let Ok(scan_root) = fs::canonicalize(template_root).await {
        let template_dir_glob = glob::glob(
            scan_root
                .join("**/*.html")
                .to_str()
                .ok_or_else(|| SiteError::internal("invalid template directory path"))?,
        )
        .map_err(|error| {
            SiteError::internal(format!("failed to read template directory: {error}"))
        })?;

        for path in template_dir_glob.flatten() {
            if let Some(name) = path.file_name().and_then(|name| name.to_str())
                && !templates.contains_key(name)
                && let Ok(relative) = path.strip_prefix(&scan_root)
                && fs::metadata(&path)
                    .await
                    .is_ok_and(|metadata| metadata.is_file())
            {
                match read_template_file(&scan_root, relative).await {
                    Ok(text) => {
                        templates.insert(
                            name.to_string(),
                            TemplateSource {
                                text,
                                origin: TemplateOrigin::Theme,
                            },
                        );
                    }
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(
                            SiteError::internal(format!("Could not read {name}: {error}")).into(),
                        );
                    }
                }
            }
        }
    }

    // Register as a batch so includes need not sort before their callers.
    // A parent may be inherited from a fallback tree not scanned for partials.
    loop {
        let err = match tera
            .add_raw_templates(templates.iter().map(|(name, source)| (name, &source.text)))
        {
            Ok(()) => return Ok(tera),
            Err(err) => err,
        };

        if let tera::ErrorKind::MissingParent { parent, .. } = err.kind()
            && !templates.contains_key(parent)
            && let Ok(source) = resolve_template_source(template_root, override_root, parent).await
        {
            templates.insert(parent.clone(), source);
            continue;
        }

        return Err(TemplateSetError {
            error: err.into(),
            origins: templates
                .into_iter()
                .filter(|(_, source)| {
                    matches!(
                        source.origin,
                        TemplateOrigin::Override | TemplateOrigin::Draft
                    )
                })
                .map(|(name, source)| (name, source.origin))
                .collect(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn draft_and_live_compilation_agree_on_selected_theme_and_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let theme = temp.path().join("custom");
        let fallback = temp.path().join("default");
        let overrides = temp.path().join("overrides");
        for root in [&theme, &fallback, &overrides] {
            fs::create_dir(root).await?;
        }

        fs::write(
            fallback.join("layout.xml"),
            "{% block body %}{% endblock %}",
        )
        .await?;
        fs::write(theme.join("badge.html"), "<b>theme partial</b>").await?;
        fs::write(overrides.join("page.html"), "<p>stored override</p>").await?;
        let draft = "{% extends \"layout.xml\" %}{% block body %}{% include \"badge.html\" %}{% endblock %}";
        assert!(
            validate_template_draft(&theme, &overrides, "page.html", draft)
                .await
                .is_ok()
        );
        let stored = load_site_templates(&theme, &overrides)
            .await
            .map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(
            stored.render("page.html", &tera::Context::new())?,
            "<p>stored override</p>"
        );

        fs::write(overrides.join("page.html"), draft).await?;
        let applied = load_site_templates(&theme, &overrides)
            .await
            .map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(
            applied.render("page.html", &tera::Context::new())?,
            "<b>theme partial</b>"
        );

        Ok(())
    }

    #[tokio::test]
    async fn diagnostics_distinguish_draft_and_saved_override()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let theme = temp.path().join("default");
        let overrides = temp.path().join("overrides");
        fs::create_dir(&overrides).await?;
        let broken = "<p>first line</p>\n{% include \"missing.html\" %}";
        fs::write(overrides.join("post.html"), broken).await?;

        let failure =
            validate_template_draft(&theme, &overrides, "page.html", "<p>draft</p>").await;
        let Some(failure) = failure.err() else {
            return Err(io::Error::other("expected an error in the saved override").into());
        };
        assert!(failure.details.contains("post.html:2:"));
        assert!(failure.details.contains("missing.html"));
        assert!(
            failure
                .overrides
                .contains(&("post.html".to_string(), "site override"))
        );
        assert!(
            validate_template_draft(&theme, &overrides, "post.html", "<p>draft</p>")
                .await
                .is_ok()
        );
        assert_eq!(
            fs::read_to_string(overrides.join("post.html")).await?,
            broken
        );
        assert!(load_site_templates(&theme, &overrides).await.is_err());

        Ok(())
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn late_bound_parent_cannot_escape_template_root()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let theme = temp.path().join("custom");
        let overrides = temp.path().join("overrides");
        fs::create_dir(&theme).await?;
        let outside = temp.path().join("outside.html");
        fs::write(&outside, "{% block body %}secret{% endblock %}").await?;
        fs::symlink(&outside, theme.join("alias.html")).await?;

        for parent in [
            "../outside.html",
            "alias.html",
            outside.to_str().unwrap_or_default(),
        ] {
            let draft =
                format!(r#"{{% extends "{parent}" %}}{{% block body %}}draft{{% endblock %}}"#);
            let failure = validate_template_draft(&theme, &overrides, "page.html", &draft).await;
            let Some(failure) = failure.err() else {
                return Err(io::Error::other("unsafe parent was loaded").into());
            };
            assert!(failure.details.contains(parent));
            assert!(!failure.details.contains("secret"));
        }

        Ok(())
    }
}
