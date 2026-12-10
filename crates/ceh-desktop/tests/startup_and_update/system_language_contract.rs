use ceh_desktop::pick_language;

fn tags(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn the_first_translated_system_locale_wins() {
    assert_eq!(pick_language(tags(&["es-ES", "en-US"])), "es");
    assert_eq!(pick_language(tags(&["de-DE", "ru-RU", "en-US"])), "ru");
    assert_eq!(pick_language(tags(&["zh-Hans-CN"])), "zh");
    assert_eq!(pick_language(tags(&["ZH_cn"])), "zh");
}

#[test]
fn an_untranslated_or_missing_locale_falls_back_to_english() {
    assert_eq!(pick_language(tags(&["de-DE", "fr-FR"])), "en");
    assert_eq!(pick_language(tags(&[])), "en");
    assert_eq!(pick_language(tags(&[""])), "en");
}
