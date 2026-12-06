//! The interface language: French when Windows displays French, English otherwise.
//! The settings window's strings are in `translations/`; the few native ones are here.

use std::sync::OnceLock;

use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// `SHOJISCREENS_LANGUAGE=fr` or `en` overrides the Windows display language.
pub fn french() -> bool {
    static FRENCH: OnceLock<bool> = OnceLock::new();
    *FRENCH.get_or_init(|| match std::env::var("SHOJISCREENS_LANGUAGE").as_deref() {
        Ok("fr") => true,
        Ok("en") => false,
        // The low 10 bits are the primary language; 0x0C is French.
        _ => (unsafe { GetUserDefaultUILanguage() } & 0x3FF) == 0x0C,
    })
}

/// The language code for the settings window's bundled translations; empty means English.
pub fn code() -> &'static str {
    if french() { "fr" } else { "" }
}

/// A native string in the interface language.
pub fn tr(english: &'static str) -> &'static str {
    translate(english, french())
}

fn translate(english: &'static str, french: bool) -> &'static str {
    if !french {
        return english;
    }
    match english {
        "Settings" => "Paramètres",
        "Presets" => "Préréglages",
        "Pause" => "Suspendre",
        "Quit" => "Quitter",
        "ShojiScreens (paused)" => "ShojiScreens (suspendu)",
        "Two snap bars" => "Deux barres d’ancrage",
        "The Windows snap bar is on and covers the ShojiScreens bar. Click here to turn it off: Explorer restarts for a moment." => {
            "La barre d’ancrage de Windows est activée et recouvre celle de ShojiScreens. Cliquez ici pour la désactiver : l’Explorateur redémarre un instant."
        }
        "Fix or delete this file, then open the settings again." => {
            "Corrigez ou supprimez ce fichier, puis rouvrez les paramètres."
        }
        "The settings window cannot open:" => "La fenêtre des paramètres ne peut pas s’ouvrir :",
        "New preset" => "Nouveau préréglage",
        "Grid" => "Grille",
        "copy" => "copie",
        "2 columns" => "2 colonnes",
        "Two thirds, one third" => "Deux tiers, un tiers",
        "3 columns" => "3 colonnes",
        "3 columns, wide center" => "3 colonnes, centre large",
        "4 columns" => "4 colonnes",
        "Half and two quarters" => "Moitié et deux quarts",
        "2 × 2 grid" => "Grille 2 × 2",
        "3 × 2 grid" => "Grille 3 × 2",
        "4 × 2 grid" => "Grille 4 × 2",
        "2 rows" => "2 lignes",
        "3 rows" => "3 lignes",
        "My setup" => "Ma disposition",
        "Disconnected monitor" => "Écran déconnecté",
        "No layout for the keyboard shortcuts" => "Aucune disposition pour les raccourcis clavier",
        "{layout} has zones 1 to {count}." => "{layout} a les zones 1 à {count}.",
        "Zone {n} is empty space." => "La zone {n} est un espace vide.",
        "No zone further that way." => "Aucune zone plus loin de ce côté.",
        "Another app uses these keyboard shortcuts, so they do nothing: {}." => {
            "Une autre application utilise ces raccourcis clavier, ils ne font donc rien : {}."
        }
        "Keyboard shortcuts" => "Raccourcis clavier",
        "No window to place" => "Aucune fenêtre à placer",
        "Zone {n} of {layout}" => "Zone {n} de {layout}",
        "This window runs as administrator: Windows does not let ShojiScreens move it." => {
            "Cette fenêtre s’exécute en tant qu’administrateur : Windows ne laisse pas ShojiScreens la déplacer."
        }
        "Windows did not let ShojiScreens move this window." => {
            "Windows n’a pas laissé ShojiScreens déplacer cette fenêtre."
        }
        "Removed." => "Retiré.",
        "Choose a letter, a digit, an F key or an arrow." => {
            "Choisissez une lettre, un chiffre, une touche F ou une flèche."
        }
        "Add Alt or Win to that key." => "Ajoutez Alt ou Win à cette touche.",
        "Alt alone is not enough: add Ctrl, Shift or Win." => {
            "Alt seul ne suffit pas : ajoutez Ctrl, Maj ou Win."
        }
        "On your keyboard, {key} types {char}. Choose another one." => {
            "Sur votre clavier, {key} tape {char}. Choisissez-en un autre."
        }
        "ShojiScreens uses {key} to place windows. The keyboard shortcut stays as it was." => {
            "ShojiScreens utilise {key} pour placer les fenêtres. Le raccourci clavier reste tel qu’il était."
        }
        "The preset {name} already uses {key}. The keyboard shortcut stays as it was." => {
            "Le préréglage {name} utilise déjà {key}. Le raccourci clavier reste tel qu’il était."
        }
        "Saved." => "Enregistré.",
        "Saved, but another app uses {key}: it does nothing for now." => {
            "Enregistré, mais une autre application utilise {key} : il ne fait rien pour l’instant."
        }
        _ => english,
    }
}

#[cfg(test)]
mod tests {
    use super::translate;

    #[test]
    fn every_native_string_has_a_french_translation() {
        for english in [
            "Settings",
            "Presets",
            "Pause",
            "Quit",
            "ShojiScreens (paused)",
            "Two snap bars",
            "The Windows snap bar is on and covers the ShojiScreens bar. Click here to turn it off: Explorer restarts for a moment.",
            "Fix or delete this file, then open the settings again.",
            "The settings window cannot open:",
            "New preset",
            "Grid",
            "copy",
            "2 columns",
            "Two thirds, one third",
            "3 columns",
            "3 columns, wide center",
            "4 columns",
            "Half and two quarters",
            "2 × 2 grid",
            "3 × 2 grid",
            "4 × 2 grid",
            "2 rows",
            "3 rows",
            "My setup",
            "Disconnected monitor",
            "No layout for the keyboard shortcuts",
            "{layout} has zones 1 to {count}.",
            "Zone {n} is empty space.",
            "No zone further that way.",
            "Another app uses these keyboard shortcuts, so they do nothing: {}.",
            "Keyboard shortcuts",
            "No window to place",
            "Zone {n} of {layout}",
            "This window runs as administrator: Windows does not let ShojiScreens move it.",
            "Windows did not let ShojiScreens move this window.",
            "Removed.",
            "Choose a letter, a digit, an F key or an arrow.",
            "Add Alt or Win to that key.",
            "Alt alone is not enough: add Ctrl, Shift or Win.",
            "On your keyboard, {key} types {char}. Choose another one.",
            "ShojiScreens uses {key} to place windows. The keyboard shortcut stays as it was.",
            "The preset {name} already uses {key}. The keyboard shortcut stays as it was.",
            "Saved.",
            "Saved, but another app uses {key}: it does nothing for now.",
        ] {
            assert_ne!(translate(english, true), english, "{english}");
            assert_eq!(translate(english, false), english);
        }
    }
}
