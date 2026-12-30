//! The mod's texts, in English and in French.
//!
//! Kerosene translates an addon's text only when it is, word for word, one of Kerosene's
//! own strings, and its addon interface does not say which language the player chose. So
//! the mod carries its own translations and finds the language itself: the `language`
//! setting, or with `"auto"` the one Kerosene is set to (`Kerosene\settings.ini`, beside
//! the plugin), or English.
//!
//! The log file stays in English whatever the language.

use std::path::Path;

use crate::mapper::GameWeather;
use crate::weather_api::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    French,
}

impl Language {
    /// The language of a tag such as `fr`, `fr-FR` or `en_US`. `None` for a language the
    /// mod has no texts in.
    pub fn from_tag(tag: &str) -> Option<Language> {
        let tag = tag.trim().to_ascii_lowercase();
        let primary = tag.split(['-', '_']).next().unwrap_or("");
        match primary {
            "en" | "english" => Some(Language::English),
            "fr" | "french" | "francais" | "français" => Some(Language::French),
            _ => None,
        }
    }

    /// The two-letter code, as Open-Meteo's city search takes it.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::French => "fr",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::French => "French",
        }
    }
}

/// The value of the `language` setting that follows Kerosene.
pub const AUTO: &str = "auto";

/// Whether `value` is something the `language` setting can be.
pub fn is_valid_setting(value: &str) -> bool {
    value == AUTO || Language::from_tag(value).is_some()
}

/// The language to use: the setting when it names one, else Kerosene's, else English.
/// `dir` is the plugin's folder.
pub fn detect(setting: &str, dir: &Path) -> Language {
    Language::from_tag(setting)
        .or_else(|| kerosene_language(dir))
        .unwrap_or(Language::English)
}

/// The language Kerosene's menu is set to, when Kerosene is installed beside the plugin
/// and the mod has texts in that language.
fn kerosene_language(dir: &Path) -> Option<Language> {
    crate::kerosene::setting(dir, "language").and_then(|tag| Language::from_tag(&tag))
}

/// A row of the menu: its name, and the help line under it.
pub struct RowText {
    pub label: &'static str,
    pub description: &'static str,
}

/// Every fixed text of the menu page.
pub struct MenuTexts {
    pub now_header: &'static str,
    pub weather: RowText,
    pub status: RowText,
    pub settings_header: &'static str,
    pub enabled: RowText,
    pub city: RowText,
    pub city_prompt: &'static str,
    pub update_every: RowText,
    pub change_time: RowText,
    pub wind: RowText,
    pub clock: RowText,
    pub pause_during_missions: RowText,
    pub notifications: RowText,
    pub actions_header: &'static str,
    pub update_now: RowText,
    pub apply_again: RowText,
    /// The link to the second page, and that page's title.
    pub weather_types: RowText,
    pub weather_type_description: &'static str,
    pub weather_type_prompt: &'static str,
    /// The page shown when the VISE plugin did not start.
    pub not_started_description: &'static str,
}

static ENGLISH: MenuTexts = MenuTexts {
    now_header: "Now",
    weather: RowText {
        label: "Weather",
        description: "The last report from Open-Meteo for the city.",
    },
    status: RowText {
        label: "Status",
        description: "What the mod is doing.",
    },
    settings_header: "Settings",
    enabled: RowText {
        label: "Enabled",
        description: "Makes the game's weather follow the real weather. Off: the mod does nothing and asks for nothing.",
    },
    city: RowText {
        label: "City",
        description: "The city whose weather the game follows. Type its name: it is looked up with Open-Meteo.",
    },
    city_prompt: "City name",
    update_every: RowText {
        label: "Update Every",
        description: "How often the weather is fetched.",
    },
    change_time: RowText {
        label: "Change Time",
        description: "How long the game takes to change from one weather to the next. 0 changes it at once.",
    },
    wind: RowText {
        label: "Wind",
        description: "Follows the real wind speed. Not yet checked in the game.",
    },
    clock: RowText {
        label: "Clock",
        description: "Sets the game clock to the city's local time, once a second. Not yet checked in the game.",
    },
    pause_during_missions: RowText {
        label: "Pause During Missions",
        description: "Leaves the weather to the game while a story mission runs, and puts it back afterwards.",
    },
    notifications: RowText {
        label: "Notifications",
        description: "Shows a short message when the weather changes.",
    },
    actions_header: "Actions",
    update_now: RowText {
        label: "Update Now",
        description: "Fetches the weather now instead of waiting for the next update.",
    },
    apply_again: RowText {
        label: "Apply Again",
        description: "Sets the game's weather again, for when the game changed it.",
    },
    weather_types: RowText {
        label: "Weather Types",
        description: "The game's weather type for each kind of weather. Change one only if the game does not show it.",
    },
    weather_type_description: "The game's name for this weather, lower case, as the game's files have it.",
    weather_type_prompt: "Weather type name",
    not_started_description: "The mod runs as a VISE plugin. It was not started: see live_leonida_weather.log and ViceHook.log.",
};

static FRENCH: MenuTexts = MenuTexts {
    now_header: "Maintenant",
    weather: RowText {
        label: "Météo",
        description: "Le dernier relevé d'Open-Meteo pour la ville.",
    },
    status: RowText {
        label: "État",
        description: "Ce que fait le mod.",
    },
    settings_header: "Réglages",
    enabled: RowText {
        label: "Activé",
        description: "La météo du jeu suit la météo réelle. Désactivé : le mod ne fait rien et ne demande rien.",
    },
    city: RowText {
        label: "Ville",
        description: "La ville dont le jeu suit la météo. Tapez son nom : elle est recherchée avec Open-Meteo.",
    },
    city_prompt: "Nom de la ville",
    update_every: RowText {
        label: "Mise à jour toutes les",
        description: "La fréquence à laquelle la météo est récupérée.",
    },
    change_time: RowText {
        label: "Durée du changement",
        description: "Le temps que met le jeu à passer d'une météo à la suivante. 0 : changement immédiat.",
    },
    wind: RowText {
        label: "Vent",
        description: "Suit la vitesse réelle du vent. Pas encore vérifié en jeu.",
    },
    clock: RowText {
        label: "Horloge",
        description: "Règle l'horloge du jeu sur l'heure locale de la ville, une fois par seconde. Pas encore vérifié en jeu.",
    },
    pause_during_missions: RowText {
        label: "Pause pendant les missions",
        description: "Laisse la météo au jeu pendant une mission de l'histoire, puis la remet ensuite.",
    },
    notifications: RowText {
        label: "Notifications",
        description: "Affiche un court message quand la météo change.",
    },
    actions_header: "Actions",
    update_now: RowText {
        label: "Mettre à jour maintenant",
        description: "Récupère la météo tout de suite, sans attendre la prochaine mise à jour.",
    },
    apply_again: RowText {
        label: "Réappliquer",
        description: "Remet la météo dans le jeu, au cas où le jeu l'aurait changée.",
    },
    weather_types: RowText {
        label: "Types de météo",
        description: "Le type de météo du jeu pour chaque sorte de météo. N'en changez un que si le jeu ne l'affiche pas.",
    },
    weather_type_description: "Le nom que le jeu donne à cette météo, en minuscules, comme dans les fichiers du jeu.",
    weather_type_prompt: "Nom du type de météo",
    not_started_description: "Le mod fonctionne comme plugin VISE. Il n'a pas démarré : voir live_leonida_weather.log et ViceHook.log.",
};

/// A temperature or a speed as a whole number, without the "-0" that rounding -0.4 gives.
fn whole(value: f64) -> f64 {
    value.round() + 0.0
}

impl Language {
    pub fn menu(self) -> &'static MenuTexts {
        match self {
            Language::English => &ENGLISH,
            Language::French => &FRENCH,
        }
    }

    /// A kind of weather, as shown to the player.
    pub fn weather(self, weather: GameWeather) -> &'static str {
        match self {
            Language::English => weather.label(),
            Language::French => match weather {
                GameWeather::ExtraSunny => "Ensoleillé",
                GameWeather::Clear => "Dégagé",
                GameWeather::Clouds => "Partiellement nuageux",
                GameWeather::Overcast => "Couvert",
                GameWeather::Foggy => "Brouillard",
                GameWeather::Clearing => "Bruine",
                GameWeather::Rain => "Pluie",
                GameWeather::HeavyRain => "Forte pluie",
                GameWeather::Thunder => "Orage",
            },
        }
    }

    /// The message shown when the weather changes. `place` may be empty.
    pub fn notification(self, place: &str, weather: GameWeather, temperature_c: f64) -> String {
        let label = self.weather(weather);
        let temperature_c = whole(temperature_c);
        match self {
            Language::English => {
                let place = if place.is_empty() {
                    "Live weather"
                } else {
                    place
                };
                format!("{place}: {label}, {temperature_c:.0}\u{00B0}C")
            }
            Language::French => {
                let place = if place.is_empty() {
                    "Météo réelle"
                } else {
                    place
                };
                format!("{place} : {label}, {temperature_c:.0} \u{00B0}C")
            }
        }
    }

    /// The menu's line on the last report. `country` (may be empty) tells apart two
    /// places of one name: a city typed with a slip can be a village somewhere else.
    pub fn weather_line(
        self,
        place: &str,
        country: &str,
        weather: GameWeather,
        temperature_c: f64,
        wind_kmh: f64,
    ) -> String {
        let label = self.weather(weather);
        let (temperature_c, wind_kmh) = (whole(temperature_c), whole(wind_kmh));
        let place = if country.is_empty() || country == place {
            place.to_string()
        } else {
            format!("{place} ({country})")
        };
        match self {
            Language::English => {
                format!("{place}: {label}, {temperature_c:.0}\u{00B0}C, wind {wind_kmh:.0} km/h")
            }
            Language::French => {
                format!("{place} : {label}, {temperature_c:.0} \u{00B0}C, vent {wind_kmh:.0} km/h")
            }
        }
    }

    pub fn no_report(self) -> &'static str {
        match self {
            Language::English => "No report yet",
            Language::French => "Pas encore de relevé",
        }
    }

    pub fn status_off(self) -> &'static str {
        match self {
            Language::English => "Off",
            Language::French => "Désactivé",
        }
    }

    pub fn status_paused_for_mission(self) -> &'static str {
        match self {
            Language::English => "Paused: a mission is running",
            Language::French => "En pause : une mission est en cours",
        }
    }

    pub fn status_following(self) -> &'static str {
        match self {
            Language::English => "Following the real weather",
            Language::French => "Suit la météo réelle",
        }
    }

    pub fn status_not_taken(self) -> &'static str {
        match self {
            Language::English => "The game has not taken the weather yet",
            Language::French => "Le jeu n'a pas encore pris la météo",
        }
    }

    pub fn status_waiting(self) -> &'static str {
        match self {
            Language::English => "Waiting for Open-Meteo",
            Language::French => "En attente d'Open-Meteo",
        }
    }

    /// The status while no report came because the last request failed.
    pub fn status_failed(self, error: &ApiError) -> String {
        match self {
            Language::English => format!("No weather yet: {error}"),
            Language::French => {
                let reason = match error {
                    ApiError::Http(reason) => format!("la requête a échoué ({reason})"),
                    ApiError::Json(reason) => format!("réponse inattendue ({reason})"),
                    ApiError::Api(reason) => format!("Open-Meteo a refusé la requête ({reason})"),
                    ApiError::MissingField(field) => format!("la réponse n'a pas de champ {field}"),
                    ApiError::CityNotFound(city) => format!("aucune ville nommée « {city} »"),
                };
                format!("Pas encore de météo : {reason}")
            }
        }
    }

    /// What a live row shows when the VISE plugin is not running.
    pub fn not_running(self) -> &'static str {
        match self {
            Language::English => "Not running",
            Language::French => "Non démarré",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn with_kerosene(settings: &[u8]) -> TempDir {
        let dir = TempDir::new("i18n");
        std::fs::create_dir_all(dir.path().join("Kerosene")).unwrap();
        std::fs::write(dir.path().join("Kerosene").join("settings.ini"), settings).unwrap();
        dir
    }

    #[test]
    fn language_tags_are_read() {
        for tag in [
            "fr",
            "FR",
            "fr-FR",
            "fr_CA",
            " fr-fr ",
            "French",
            "français",
        ] {
            assert_eq!(Language::from_tag(tag), Some(Language::French), "{tag}");
        }
        for tag in ["en", "en-US", "EN_gb", "english"] {
            assert_eq!(Language::from_tag(tag), Some(Language::English), "{tag}");
        }
        for tag in ["", "auto", "de-DE", "frisian", "e", "zh-CN"] {
            assert_eq!(Language::from_tag(tag), None, "{tag}");
        }
        assert!(is_valid_setting("auto"));
        assert!(is_valid_setting("fr"));
        assert!(!is_valid_setting("klingon"));
    }

    #[test]
    fn auto_follows_kerosene() {
        let french =
            with_kerosene(b"menu_sound_volume=80\r\nlanguage=fr-FR\r\ntext_nudge=0.0000\r\n");
        assert_eq!(detect("auto", french.path()), Language::French);

        let english = with_kerosene(b"language=en-US\n");
        assert_eq!(detect("auto", english.path()), Language::English);

        let spaced = with_kerosene(b"  language = fr-FR  \n");
        assert_eq!(detect("auto", spaced.path()), Language::French);
    }

    #[test]
    fn auto_is_english_without_kerosene_or_for_a_language_the_mod_lacks() {
        let none = TempDir::new("i18n-none");
        assert_eq!(detect("auto", none.path()), Language::English);

        let german = with_kerosene(b"language=de-DE\n");
        assert_eq!(detect("auto", german.path()), Language::English);

        let no_key = with_kerosene(b"experimental=1\nlanguage_pack=fr\n");
        assert_eq!(detect("auto", no_key.path()), Language::English);

        // A file that is not text does not stop anything.
        let binary = with_kerosene(&[0xFF, 0xFE, 0x00, 0x9F, b'\n']);
        assert_eq!(detect("auto", binary.path()), Language::English);
    }

    #[test]
    fn the_setting_wins_over_kerosene() {
        let french = with_kerosene(b"language=fr-FR\n");
        assert_eq!(detect("en", french.path()), Language::English);
        let english = with_kerosene(b"language=en-US\n");
        assert_eq!(detect("fr", english.path()), Language::French);
    }

    fn rows(texts: &MenuTexts) -> Vec<&RowText> {
        vec![
            &texts.weather,
            &texts.status,
            &texts.enabled,
            &texts.city,
            &texts.update_every,
            &texts.change_time,
            &texts.wind,
            &texts.clock,
            &texts.pause_during_missions,
            &texts.notifications,
            &texts.update_now,
            &texts.apply_again,
            &texts.weather_types,
        ]
    }

    #[test]
    fn every_text_is_there_and_fits_kerosene_s_limits() {
        for language in [Language::English, Language::French] {
            let texts = language.menu();
            let mut labels: Vec<&str> = rows(texts).iter().map(|row| row.label).collect();
            labels.extend([
                texts.now_header,
                texts.settings_header,
                texts.actions_header,
            ]);
            labels.extend(GameWeather::ALL.map(|weather| language.weather(weather)));
            for label in &labels {
                assert!(!label.is_empty());
                // KEROSENE_MAX_LABEL: longer text is cut.
                assert!(label.len() <= 96, "{label}");
            }
            // A row is found by its label: no two may be the same.
            let mut unique = labels.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), labels.len(), "{language:?}: {labels:?}");

            let mut descriptions: Vec<&str> =
                rows(texts).iter().map(|row| row.description).collect();
            descriptions.extend([
                texts.weather_type_description,
                texts.not_started_description,
            ]);
            for description in descriptions {
                assert!(!description.is_empty());
                // KEROSENE_MAX_DESCRIPTION.
                assert!(description.len() <= 512, "{description}");
            }
            for prompt in [texts.city_prompt, texts.weather_type_prompt] {
                assert!(!prompt.is_empty() && prompt.len() <= 96);
            }
        }
    }

    #[test]
    fn french_is_french() {
        let english = Language::English.menu();
        let french = Language::French.menu();
        // Every help line is translated: none is left as the English one.
        for (en, fr) in rows(english).iter().zip(rows(french)) {
            assert_ne!(en.description, fr.description);
        }
        assert_eq!(french.enabled.label, "Activé");
        assert_eq!(Language::French.weather(GameWeather::Thunder), "Orage");
        assert_eq!(
            Language::English.weather(GameWeather::Thunder),
            "Thunderstorm"
        );
    }

    #[test]
    fn messages_are_written_in_the_language() {
        assert_eq!(
            Language::English.notification("Miami", GameWeather::Rain, 24.6),
            "Miami: Rain, 25\u{00B0}C"
        );
        assert_eq!(
            Language::French.notification("Miami", GameWeather::Rain, 24.6),
            "Miami : Pluie, 25 \u{00B0}C"
        );
        assert_eq!(
            Language::French.notification("", GameWeather::Clear, -0.4),
            "Météo réelle : Dégagé, 0 \u{00B0}C"
        );
        assert_eq!(
            Language::French.weather_line("Paris", "", GameWeather::Overcast, 7.2, 14.4),
            "Paris : Couvert, 7 \u{00B0}C, vent 14 km/h"
        );
        // The country shows a slip of the keyboard: this is not Seattle.
        assert_eq!(
            Language::French.weather_line(
                "Seatle",
                "Royaume-Uni",
                GameWeather::ExtraSunny,
                6.1,
                23.4
            ),
            "Seatle (Royaume-Uni) : Ensoleillé, 6 \u{00B0}C, vent 23 km/h"
        );
        // A city state is not named twice.
        assert_eq!(
            Language::English.weather_line(
                "Singapore",
                "Singapore",
                GameWeather::HeavyRain,
                25.0,
                7.0
            ),
            "Singapore: Heavy rain, 25\u{00B0}C, wind 7 km/h"
        );
        assert_eq!(
            (Language::English.code(), Language::French.code()),
            ("en", "fr")
        );
        assert_eq!(
            Language::English.status_failed(&ApiError::Http("timeout".to_string())),
            "No weather yet: request failed: timeout"
        );
        assert_eq!(
            Language::French.status_failed(&ApiError::Http("timeout".to_string())),
            "Pas encore de météo : la requête a échoué (timeout)"
        );
        assert_eq!(
            Language::French.status_failed(&ApiError::CityNotFound("Zzyzx".to_string())),
            "Pas encore de météo : aucune ville nommée « Zzyzx »"
        );
    }
}
