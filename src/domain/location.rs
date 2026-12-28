use nsh_core::platform::Locale;

use super::location_data::{CITY_CODES, PROVINCE_CODES, REGION_CODES};
use super::settings::UserLocation;

fn province_label(code: &str, locale: Locale) -> String {
    crate::translate(locale, &format!("location.province.{code}"))
}

fn city_label(code: &str, locale: Locale) -> String {
    crate::translate(locale, &format!("location.city.{code}"))
}

pub type LocationEntry = (&'static str, String);
pub type ProvinceEntry = (&'static str, String, Vec<LocationEntry>);

pub fn provinces(locale: Locale) -> Vec<ProvinceEntry> {
    PROVINCE_CODES
        .iter()
        .map(|code| {
            let prefix = &code[..2];
            let cities = CITY_CODES
                .iter()
                .filter(|city_code| city_code.starts_with(prefix))
                .map(|city_code| (*city_code, city_label(city_code, locale)))
                .collect();
            (*code, province_label(code, locale), cities)
        })
        .collect()
}

pub fn province_cities(province_code: &str, locale: Locale) -> Vec<(&'static str, String)> {
    let prefix = province_code.get(..2).unwrap_or("");
    CITY_CODES
        .iter()
        .filter(|city_code| city_code.starts_with(prefix))
        .map(|city_code| (*city_code, city_label(city_code, locale)))
        .collect()
}

pub fn province_name(code: &str, locale: Locale) -> Option<String> {
    PROVINCE_CODES
        .contains(&code)
        .then(|| province_label(code, locale))
}

pub fn city_name(code: &str, locale: Locale) -> Option<String> {
    CITY_CODES
        .contains(&code)
        .then(|| city_label(code, locale))
}

pub fn all_region_codes() -> &'static [&'static str] {
    REGION_CODES
}

pub fn region_display_name(code: &str, locale: Locale) -> String {
    let key = format!("location.region.{}", code.to_ascii_lowercase());
    if crate::has_translation(locale, &key) {
        crate::translate(locale, &key)
    } else {
        code.to_owned()
    }
}

pub fn location_input_text(location: Option<&UserLocation>, locale: Locale) -> String {
    let Some(location) = location else {
        return String::new();
    };
    if location.region == "CN" && locale.language() == "zh" {
        if let Some(city) = location
            .city
            .as_deref()
            .and_then(|code| city_name(code, locale))
        {
            return city;
        }
        if let Some(province) = location
            .province
            .as_deref()
            .and_then(|code| province_name(code, locale))
        {
            return province;
        }
        return region_display_name("CN", locale);
    }
    region_display_name(&location.region, locale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::zh_cn;

    #[test]
    fn groups_cities_under_provinces() {
        let locale = Locale::EN_US;
        let all = provinces(locale);
        assert_eq!(all.len(), PROVINCE_CODES.len());
        let beijing = all
            .iter()
            .find(|(code, _, _)| *code == "110000")
            .expect("beijing province");
        assert_eq!(
            beijing.1,
            crate::translate(locale, "location.province.110000")
        );
        let expected_cities: Vec<_> = CITY_CODES
            .iter()
            .filter(|code| code.starts_with("11"))
            .copied()
            .collect();
        assert_eq!(
            beijing.2.iter().map(|(code, _)| *code).collect::<Vec<_>>(),
            expected_cities
        );
        assert!(beijing.2.iter().all(|(_, label)| !label.is_empty()));

        let direct = province_cities("110000", locale);
        assert_eq!(direct, beijing.2);
        assert_eq!(province_cities("110", locale), direct);
        assert!(province_cities("999999", locale).is_empty());
        assert!(
            province_cities("", locale)
                .iter()
                .all(|(code, _)| CITY_CODES.contains(code))
        );
    }

    #[test]
    fn looks_up_names_and_falls_back_for_unknown_codes() {
        let locale = Locale::EN_US;
        assert_eq!(
            province_name("110000", locale),
            Some(crate::translate(locale, "location.province.110000"))
        );
        assert_eq!(province_name("999999", locale), None);
        assert_eq!(
            city_name("110100", locale),
            Some(crate::translate(locale, "location.city.110100"))
        );
        assert_eq!(city_name("999999", locale), None);
        assert!(all_region_codes().contains(&"CN"));
        assert!(all_region_codes().contains(&"US"));
        assert_eq!(
            region_display_name("cn", locale),
            crate::translate(locale, "location.region.cn")
        );
        assert_eq!(region_display_name("ZZ", locale), "ZZ");
    }

    #[test]
    fn formats_location_input_text_for_locale_and_level() {
        let zh = zh_cn();
        let en = Locale::EN_US;
        assert_eq!(location_input_text(None, zh), String::new());

        let city = UserLocation {
            region: "CN".into(),
            province: Some("110000".into()),
            city: Some("110100".into()),
        };
        assert_eq!(
            location_input_text(Some(&city), zh),
            crate::translate(zh, "location.city.110100")
        );
        assert_eq!(
            location_input_text(Some(&city), en),
            crate::translate(en, "location.region.cn")
        );

        let province = UserLocation {
            region: "CN".into(),
            province: Some("110000".into()),
            city: Some("unknown".into()),
        };
        assert_eq!(
            location_input_text(Some(&province), zh),
            crate::translate(zh, "location.province.110000")
        );

        let region_only = UserLocation {
            region: "CN".into(),
            province: None,
            city: None,
        };
        assert_eq!(
            location_input_text(Some(&region_only), zh),
            crate::translate(zh, "location.region.cn")
        );

        let us = UserLocation {
            region: "US".into(),
            province: None,
            city: None,
        };
        assert_eq!(
            location_input_text(Some(&us), zh),
            crate::translate(zh, "location.region.us")
        );

        let unknown = UserLocation {
            region: "ZZ".into(),
            province: None,
            city: None,
        };
        assert_eq!(location_input_text(Some(&unknown), zh), "ZZ");
    }
}
