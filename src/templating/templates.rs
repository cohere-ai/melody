use super::util::new_jinja_env;
use crate::errors::MelodyError;
use minijinja::Environment;
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

const CHAT_TEMPLATE: &str = "chat_template.jinja";

pub(super) struct Builtin {
    name: &'static str,
    source: &'static str,
    diagnostic: OnceLock<minijinja::Template<'static, 'static>>,
}

impl Builtin {
    const fn new(name: &'static str, source: &'static str) -> Self {
        Self {
            name,
            source,
            diagnostic: OnceLock::new(),
        }
    }

    fn render(&self, fields: &Map<String, Value>) -> Result<String, minijinja::Error> {
        JINJA.get_template(self.name)?.render(fields).or_else(|_| {
            // MiniJinja embeds the registered name in errors and has no public
            // setter. Only on failure, replay with the original diagnostic name.
            self.diagnostic
                .get_or_init(|| {
                    JINJA
                        .template_from_named_str(CHAT_TEMPLATE, self.source)
                        .expect("already compiled built-in template")
                })
                .render(fields)
        })
    }
}

macro_rules! builtin {
    ($name:literal) => {
        Builtin::new(
            $name,
            include_str!(concat!("../../gen/templates/jinja/", $name, ".jinja")),
        )
    };
}

// The first entry in each family is the default.
pub(super) static CMD3: [Builtin; 3] = [
    builtin!("cmd3-v1"),
    builtin!("cmd3-v2"),
    builtin!("cmd3-v3"),
];
pub(super) static CMD4: [Builtin; 3] = [
    builtin!("cmd4-v1"),
    builtin!("cmd4-v2"),
    builtin!("cmd4-hf"),
];
pub(super) static CMD5: [Builtin; 3] = [
    builtin!("cmd5"),
    builtin!("cmd5-no-escape"),
    builtin!("cmd5-strict"),
];

// These generated templates can be passed by source but are not public IDs.
static SOURCE_ONLY: [Builtin; 2] = [builtin!("cmd3-v1-hf"), builtin!("cmd5-reasoningeffort")];

fn builtins() -> impl Iterator<Item = &'static Builtin> {
    [CMD3.as_slice(), &CMD4, &CMD5, &SOURCE_ONLY]
        .into_iter()
        .flatten()
}

static JINJA: LazyLock<Environment<'static>> = LazyLock::new(|| {
    let mut env = new_jinja_env();
    for template in builtins() {
        env.add_template(template.name, template.source)
            .expect("valid built-in Jinja template");
    }
    env
});

pub(super) enum Jinja<'a> {
    Builtin(&'static Builtin),
    Custom(&'a str),
}

impl<'a> Jinja<'a> {
    pub(super) fn select(
        family: &'static [Builtin],
        template_id: Option<&str>,
        source: &'a str,
    ) -> Result<Self, MelodyError> {
        if let Some(template_id) = template_id {
            let name = match template_id {
                "cmd4_hf" => "cmd4-hf",
                other => other,
            };
            return family
                .iter()
                .find(|entry| entry.name == name)
                .map(Self::Builtin)
                .ok_or_else(|| {
                    MelodyError::TemplateValidation(format!("unknown template id: {template_id}"))
                });
        }
        if source.is_empty() {
            return Ok(Self::Builtin(&family[0]));
        }
        Ok(builtins()
            .find(|entry| entry.source == source)
            .map_or(Self::Custom(source), Self::Builtin))
    }

    pub(super) fn render(&self, fields: &Map<String, Value>) -> Result<String, MelodyError> {
        match self {
            Self::Builtin(template) => Ok(template.render(fields)?),
            Self::Custom(source) => {
                let env = CUSTOM_JINJA.get(source)?;
                Ok(env.get_template(CHAT_TEMPLATE)?.render(fields)?)
            }
        }
    }
}

const CUSTOM_CAPACITY: usize = 64;
type CachedEnv = Arc<Environment<'static>>;

#[derive(Default)]
struct CustomCache {
    entries: RwLock<VecDeque<(String, CachedEnv)>>,
}

static CUSTOM_JINJA: LazyLock<CustomCache> = LazyLock::new(CustomCache::default);

impl CustomCache {
    fn get(&self, source: &str) -> Result<CachedEnv, minijinja::Error> {
        let lookup = |entries: &VecDeque<(String, CachedEnv)>| {
            entries
                .iter()
                .find(|(key, _)| key == source)
                .map(|(_, env)| Arc::clone(env))
        };
        if let Some(env) = lookup(&self.entries.read().unwrap()) {
            return Ok(env);
        }

        // Compile outside the lock. Failed parses never enter the FIFO.
        let mut env = new_jinja_env();
        env.add_template_owned(CHAT_TEMPLATE, source.to_owned())?;
        let env = Arc::new(env);
        let mut entries = self.entries.write().unwrap();
        if let Some(existing) = lookup(&entries) {
            return Ok(existing);
        }
        if entries.len() == CUSTOM_CAPACITY {
            entries.pop_front();
        }
        entries.push_back((source.to_owned(), Arc::clone(&env)));
        Ok(env)
    }
}

pub(super) const CMD3V1_TEMPLATE: &str = include_str!("../../gen/templates/liquid/cmd3-v1.tmpl");
pub(super) const CMD3V3_TEMPLATE: &str = include_str!("../../gen/templates/liquid/cmd3-v3.tmpl");
pub(super) const CMD4V1_TEMPLATE: &str = include_str!("../../gen/templates/liquid/cmd4-v1.tmpl");

static LIQUID: LazyLock<liquid::Parser> = LazyLock::new(|| {
    liquid::ParserBuilder::with_stdlib()
        .build()
        .expect("valid Liquid standard library")
});

pub(super) fn render_liquid(
    source: &str,
    fields: &Map<String, Value>,
) -> Result<String, MelodyError> {
    static CMD3V1: LazyLock<liquid::Template> =
        LazyLock::new(|| LIQUID.parse(CMD3V1_TEMPLATE).unwrap());
    static CMD3V3: LazyLock<liquid::Template> =
        LazyLock::new(|| LIQUID.parse(CMD3V3_TEMPLATE).unwrap());
    static CMD4V1: LazyLock<liquid::Template> =
        LazyLock::new(|| LIQUID.parse(CMD4V1_TEMPLATE).unwrap());

    let template: &liquid::Template = match source {
        CMD3V1_TEMPLATE => &CMD3V1,
        CMD3V3_TEMPLATE => &CMD3V3,
        CMD4V1_TEMPLATE => &CMD4V1,
        _ => &LIQUID.parse(source)?,
    };
    Ok(template.render(&liquid::object!(&fields))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templating::{RenderCmd5Options, render_cmd5};
    use serde_json::json;

    #[test]
    fn builtins_by_source_and_id() {
        for template in builtins() {
            assert_eq!(
                JINJA.get_template(template.name).unwrap().source(),
                template.source
            );
            let owned = template.source.to_owned();
            assert!(matches!(
                Jinja::select(&CMD5, None, &owned),
                Ok(Jinja::Builtin(_))
            ));
        }
        for template in &SOURCE_ONLY {
            assert!(matches!(
                Jinja::select(&CMD5, Some(template.name), ""),
                Err(MelodyError::TemplateValidation(_))
            ));
        }
        assert!(matches!(
            Jinja::select(&CMD4, Some("cmd4_hf"), "{{ invalid"),
            Ok(Jinja::Builtin(template)) if template.name == "cmd4-hf"
        ));
    }

    #[test]
    fn builtin_errors_keep_original_filename_and_location() {
        let fields = json!({"messages": [{
            "role": "assistant",
            "tool_calls": [{"function": {"name": "search", "arguments": 42}}]
        }]});
        let template = &CMD5[0];
        let mut original = new_jinja_env();
        original
            .add_template(CHAT_TEMPLATE, template.source)
            .unwrap();
        let expected = original
            .get_template(CHAT_TEMPLATE)
            .unwrap()
            .render(&fields)
            .unwrap_err();
        for _ in 0..2 {
            let error = template.render(fields.as_object().unwrap()).unwrap_err();
            assert_eq!(error.name(), Some(CHAT_TEMPLATE));
            assert_eq!(error.to_string(), expected.to_string());
        }
    }

    #[test]
    fn custom_cache_reuses_equal_sources_and_evicts_oldest() {
        let cache = CustomCache::default();
        let source = "first: {{ value }}";
        let first = cache.get(source).unwrap();
        let owned = source.to_owned();
        assert!(Arc::ptr_eq(&first, &cache.get(&owned).unwrap()));
        for index in 0..CUSTOM_CAPACITY {
            let other = cache.get(&format!("{index}: {{{{ value }}}}")).unwrap();
            let rendered = other
                .get_template(CHAT_TEMPLATE)
                .unwrap()
                .render(json!({"value": index}))
                .unwrap();
            assert_eq!(rendered, format!("{index}: {index}"));
        }
        assert_eq!(cache.entries.read().unwrap().len(), CUSTOM_CAPACITY);
        assert!(!Arc::ptr_eq(&first, &cache.get(source).unwrap()));
        // A render holding the evicted environment can still finish.
        assert_eq!(
            first
                .get_template(CHAT_TEMPLATE)
                .unwrap()
                .render(json!({"value": 1}))
                .unwrap(),
            "first: 1"
        );
    }

    #[test]
    fn invalid_custom_templates_are_not_cached() {
        let cache = CustomCache::default();
        let source = "line one\n{% if %}";
        let expected = new_jinja_env()
            .add_template(CHAT_TEMPLATE, source)
            .unwrap_err();
        let opts = RenderCmd5Options {
            template_jinja: source,
            ..Default::default()
        };
        for _ in 0..2 {
            assert!(cache.get(source).is_err());
            assert!(cache.entries.read().unwrap().is_empty());
            let MelodyError::JinjaTemplateParsing(error) = render_cmd5(&opts).unwrap_err() else {
                panic!("expected Jinja parsing error");
            };
            assert_eq!(error.kind(), expected.kind());
            assert_eq!(error.to_string(), expected.to_string());
        }
    }
}
