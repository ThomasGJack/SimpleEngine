//! Villes toutes prêtes : lieu, fuseau, heure d'été et lumière de la ville.

use Summer::{America, Australia, Chile, Egypt, Europe, NewZealand, None};

use crate::Date;
use crate::view::Place;

/// Règle de l'heure d'été, telle qu'en 2026.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summer {
    /// Pas d'heure d'été.
    None,
    /// Du dernier dimanche de mars au dernier dimanche d'octobre.
    Europe,
    /// Du deuxième dimanche de mars au premier dimanche de novembre.
    America,
    /// Du premier dimanche d'octobre au premier dimanche d'avril.
    Australia,
    /// Du dernier dimanche de septembre au premier dimanche d'avril.
    NewZealand,
    /// Du premier dimanche de septembre au premier dimanche d'avril.
    Chile,
    /// Du dernier vendredi d'avril au dernier jeudi d'octobre.
    Egypt,
}

/// Ville.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct City {
    /// Nom français.
    pub name: &'static str,
    /// Latitude et longitude (degrés).
    pub at: [f64; 2],
    /// Heures d'avance sur le temps universel, en hiver.
    pub zone: f64,
    /// Heure d'été.
    pub summer: Summer,
    /// Lumière de la ville : 1 petite, 2 grande, 3 très grande.
    pub size: u8,
}

const fn city(name: &'static str, at: [f64; 2], zone: f64, summer: Summer, size: u8) -> City {
    City {
        name,
        at,
        zone,
        summer,
        size,
    }
}

/// Les villes connues.
pub const CITIES: [City; 120] = [
    city("Paris", [48.857, 2.352], 1.0, Europe, 3),
    city("Lyon", [45.764, 4.836], 1.0, Europe, 2),
    city("Marseille", [43.296, 5.37], 1.0, Europe, 2),
    city("Toulouse", [43.605, 1.444], 1.0, Europe, 2),
    city("Nice", [43.71, 7.262], 1.0, Europe, 2),
    city("Nantes", [47.218, -1.554], 1.0, Europe, 2),
    city("Strasbourg", [48.573, 7.752], 1.0, Europe, 2),
    city("Montpellier", [43.611, 3.877], 1.0, Europe, 2),
    city("Bordeaux", [44.838, -0.579], 1.0, Europe, 2),
    city("Lille", [50.629, 3.057], 1.0, Europe, 2),
    city("Rennes", [48.117, -1.678], 1.0, Europe, 1),
    city("Reims", [49.258, 4.032], 1.0, Europe, 1),
    city("Grenoble", [45.188, 5.725], 1.0, Europe, 1),
    city("Dijon", [47.322, 5.041], 1.0, Europe, 1),
    city("Clermont-Ferrand", [45.777, 3.087], 1.0, Europe, 1),
    city("Brest", [48.39, -4.486], 1.0, Europe, 1),
    city("Ajaccio", [41.919, 8.739], 1.0, Europe, 1),
    city("Bruxelles", [50.85, 4.352], 1.0, Europe, 2),
    city("Liège", [50.633, 5.568], 1.0, Europe, 1),
    city("Genève", [46.204, 6.143], 1.0, Europe, 2),
    city("Lausanne", [46.52, 6.634], 1.0, Europe, 1),
    city("Luxembourg", [49.612, 6.13], 1.0, Europe, 1),
    city("Monaco", [43.738, 7.425], 1.0, Europe, 2),
    city("Londres", [51.507, -0.128], 0.0, Europe, 3),
    city("Dublin", [53.35, -6.26], 0.0, Europe, 2),
    city("Édimbourg", [55.953, -3.188], 0.0, Europe, 2),
    city("Lisbonne", [38.722, -9.139], 0.0, Europe, 2),
    city("Madrid", [40.417, -3.704], 1.0, Europe, 3),
    city("Barcelone", [41.385, 2.173], 1.0, Europe, 3),
    city("Séville", [37.389, -5.984], 1.0, Europe, 2),
    city("Rome", [41.903, 12.496], 1.0, Europe, 3),
    city("Milan", [45.464, 9.19], 1.0, Europe, 3),
    city("Naples", [40.852, 14.268], 1.0, Europe, 2),
    city("Venise", [45.441, 12.316], 1.0, Europe, 1),
    city("Berlin", [52.52, 13.405], 1.0, Europe, 3),
    city("Munich", [48.135, 11.582], 1.0, Europe, 2),
    city("Hambourg", [53.551, 9.994], 1.0, Europe, 2),
    city("Amsterdam", [52.368, 4.904], 1.0, Europe, 2),
    city("Copenhague", [55.676, 12.568], 1.0, Europe, 2),
    city("Stockholm", [59.329, 18.069], 1.0, Europe, 2),
    city("Oslo", [59.914, 10.752], 1.0, Europe, 2),
    city("Tromsø", [69.649, 18.955], 1.0, Europe, 1),
    city("Helsinki", [60.17, 24.938], 2.0, Europe, 2),
    city("Reykjavik", [64.147, -21.942], 0.0, None, 1),
    city("Varsovie", [52.23, 21.012], 1.0, Europe, 2),
    city("Prague", [50.075, 14.438], 1.0, Europe, 2),
    city("Vienne", [48.208, 16.374], 1.0, Europe, 2),
    city("Budapest", [47.498, 19.04], 1.0, Europe, 2),
    city("Athènes", [37.984, 23.728], 2.0, Europe, 3),
    city("Bucarest", [44.427, 26.103], 2.0, Europe, 2),
    city("Sofia", [42.698, 23.322], 2.0, Europe, 2),
    city("Kiev", [50.45, 30.523], 2.0, Europe, 2),
    city("Istanbul", [41.008, 28.978], 3.0, None, 3),
    city("Moscou", [55.756, 37.617], 3.0, None, 3),
    city("Saint-Pétersbourg", [59.931, 30.361], 3.0, None, 3),
    city("Casablanca", [33.573, -7.59], 1.0, None, 2),
    city("Marrakech", [31.63, -7.981], 1.0, None, 2),
    city("Rabat", [34.021, -6.842], 1.0, None, 2),
    city("Alger", [36.754, 3.059], 1.0, None, 2),
    city("Tunis", [36.807, 10.182], 1.0, None, 2),
    city("Le Caire", [30.044, 31.236], 2.0, Egypt, 3),
    city("Dakar", [14.717, -17.467], 0.0, None, 2),
    city("Abidjan", [5.36, -4.008], 0.0, None, 2),
    city("Bamako", [12.639, -8.003], 0.0, None, 1),
    city("Lagos", [6.524, 3.379], 1.0, None, 3),
    city("Kinshasa", [-4.442, 15.266], 1.0, None, 3),
    city("Nairobi", [-1.292, 36.822], 3.0, None, 2),
    city("Le Cap", [-33.925, 18.424], 2.0, None, 2),
    city("Johannesburg", [-26.204, 28.047], 2.0, None, 3),
    city("Antananarivo", [-18.879, 47.508], 3.0, None, 1),
    city("Saint-Denis de La Réunion", [-20.882, 55.451], 4.0, None, 1),
    city("Dubaï", [25.205, 55.271], 4.0, None, 3),
    city("Beyrouth", [33.894, 35.502], 2.0, None, 2),
    city("Jérusalem", [31.768, 35.214], 2.0, None, 2),
    city("Téhéran", [35.689, 51.389], 3.5, None, 3),
    city("Karachi", [24.861, 67.01], 5.0, None, 3),
    city("New Delhi", [28.614, 77.209], 5.5, None, 3),
    city("Bombay", [19.076, 72.878], 5.5, None, 3),
    city("Katmandou", [27.717, 85.324], 5.75, None, 1),
    city("Bangkok", [13.756, 100.502], 7.0, None, 3),
    city("Hanoï", [21.029, 105.854], 7.0, None, 2),
    city("Singapour", [1.352, 103.82], 8.0, None, 3),
    city("Jakarta", [-6.208, 106.846], 7.0, None, 3),
    city("Hong Kong", [22.319, 114.169], 8.0, None, 3),
    city("Pékin", [39.904, 116.407], 8.0, None, 3),
    city("Shanghai", [31.23, 121.474], 8.0, None, 3),
    city("Séoul", [37.567, 126.978], 9.0, None, 3),
    city("Tokyo", [35.676, 139.65], 9.0, None, 3),
    city("Kyoto", [35.012, 135.768], 9.0, None, 2),
    city("Sydney", [-33.869, 151.209], 10.0, Australia, 3),
    city("Melbourne", [-37.814, 144.963], 10.0, Australia, 3),
    city("Perth", [-31.95, 115.86], 8.0, None, 2),
    city("Auckland", [-36.848, 174.763], 12.0, NewZealand, 2),
    city("Nouméa", [-22.276, 166.458], 11.0, None, 1),
    city("Papeete", [-17.535, -149.57], -10.0, None, 1),
    city("Honolulu", [21.307, -157.858], -10.0, None, 2),
    city("Anchorage", [61.218, -149.9], -9.0, America, 1),
    city("Vancouver", [49.283, -123.121], -8.0, America, 2),
    city("Los Angeles", [34.052, -118.244], -8.0, America, 3),
    city("San Francisco", [37.775, -122.419], -8.0, America, 3),
    city("Las Vegas", [36.17, -115.14], -8.0, America, 3),
    city("Denver", [39.739, -104.99], -7.0, America, 2),
    city("Chicago", [41.878, -87.63], -6.0, America, 3),
    city("La Nouvelle-Orléans", [29.951, -90.072], -6.0, America, 2),
    city("Mexico", [19.433, -99.133], -6.0, None, 3),
    city("New York", [40.713, -74.006], -5.0, America, 3),
    city("Miami", [25.762, -80.192], -5.0, America, 3),
    city("Montréal", [45.502, -73.567], -5.0, America, 3),
    city("Québec", [46.813, -71.208], -5.0, America, 1),
    city("La Havane", [23.114, -82.367], -5.0, America, 1),
    city("Bogota", [4.711, -74.072], -5.0, None, 3),
    city("Lima", [-12.046, -77.043], -5.0, None, 3),
    city("Fort-de-France", [14.616, -61.059], -4.0, None, 1),
    city("Pointe-à-Pitre", [16.241, -61.533], -4.0, None, 1),
    city("Cayenne", [4.922, -52.313], -3.0, None, 1),
    city("Rio de Janeiro", [-22.907, -43.173], -3.0, None, 3),
    city("São Paulo", [-23.551, -46.633], -3.0, None, 3),
    city("Buenos Aires", [-34.604, -58.382], -3.0, None, 3),
    city("Santiago", [-33.449, -70.669], -4.0, Chile, 3),
    city("Ushuaïa", [-54.802, -68.303], -3.0, None, 1),
];

/// Jour du mois du `rank`-ième jour `weekday` (0 : lundi) du mois ; `rank` 0 : le dernier.
fn nth(year: i32, month: u32, weekday: u32, rank: u32) -> u32 {
    let first = Date {
        year,
        month,
        day: 1,
    }
    .weekday();
    let day = 1 + (weekday + 7 - first) % 7;
    let last = Date::month_days(year, month);
    if rank == 0 {
        day + (last - day) / 7 * 7
    } else {
        day + (rank - 1) * 7
    }
}

impl Summer {
    /// Heure d'été ce jour-là ? Avant 1980 les règles changeaient d'un pays et d'une année à
    /// l'autre : l'heure d'hiver est gardée.
    #[must_use]
    pub fn applies(self, date: Date) -> bool {
        let y = date.year;
        if y < 1980 {
            return false;
        }
        let on = |month, weekday, rank| Date {
            year: y,
            month,
            day: nth(y, month, weekday, rank),
        };
        match self {
            None => false,
            Europe => date >= on(3, 6, 0) && date < on(10, 6, 0),
            America => date >= on(3, 6, 2) && date < on(11, 6, 1),
            Australia => date >= on(10, 6, 1) || date < on(4, 6, 1),
            NewZealand => date >= on(9, 6, 0) || date < on(4, 6, 1),
            Chile => date >= on(9, 6, 1) || date < on(4, 6, 1),
            Egypt => date >= on(4, 4, 0) && date <= on(10, 3, 0),
        }
    }
}

/// Lettres sans accent ni majuscule, pour comparer deux noms.
fn plain(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            'à' | 'â' | 'ã' | 'á' => Some('a'),
            'é' | 'è' | 'ê' | 'ë' => Some('e'),
            'ï' | 'î' | 'í' => Some('i'),
            'ô' | 'ø' | 'ó' | 'ö' => Some('o'),
            'ü' | 'û' | 'ú' => Some('u'),
            c if c.is_alphanumeric() => Some(c),
            _ => Option::None,
        })
        .collect()
}

impl City {
    /// Ville de ce nom, avec ou sans accents.
    ///
    /// # Errors
    /// Ville inconnue ; l'erreur liste celles qui existent.
    pub fn find(name: &str) -> Result<&'static Self, String> {
        let wanted = plain(name);
        (CITIES.iter())
            .find(|c| plain(c.name) == wanted)
            .ok_or_else(|| {
                format!(
                    "ville « {name} » inconnue ; donner `latitude`, `longitude` et `utc_offset`, ou l'une de : {}",
                    CITIES.map(|c| c.name).join(", ")
                )
            })
    }

    /// Lieu.
    #[must_use]
    pub fn place(&self) -> Place {
        Place {
            latitude: self.at[0],
            longitude: self.at[1],
        }
    }

    /// Heures d'avance sur le temps universel ce jour-là.
    #[must_use]
    pub fn utc_offset(&self, date: Date) -> f64 {
        self.zone + f64::from(u8::from(self.summer.applies(date)))
    }

    /// Lumière de la ville dans son ciel (0 : campagne noire, 1 : centre d'une métropole).
    #[must_use]
    pub fn glow(&self) -> f64 {
        [0.0, 0.25, 0.5, 1.0][usize::from(self.size.min(3))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_change_on_the_right_day() {
        let offset = |city: &str, date: &str| {
            City::find(city)
                .unwrap()
                .utc_offset(Date::parse(date).unwrap())
        };
        assert_eq!(offset("Lyon", "2026-12-24"), 1.0);
        assert_eq!(offset("lyon", "2026-03-28"), 1.0);
        assert_eq!(offset("LYON", "2026-03-29"), 2.0);
        assert_eq!(offset("Lyon", "2026-10-25"), 1.0);
        assert_eq!(offset("montreal", "2026-03-08"), -4.0);
        assert_eq!(offset("Sydney", "2026-01-15"), 11.0);
        assert_eq!(offset("Sydney", "2026-07-15"), 10.0);
        assert_eq!(offset("Katmandou", "2026-07-15"), 5.75);
        assert!(City::find("Atlantide").unwrap_err().contains("Lyon"));
    }
}
