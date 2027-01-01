//! Voix préfaites.
use crate::params::{Fx, Scale};
use serde::Serialize;

#[derive(Serialize)]
pub struct Voice {
    pub id: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    pub group: &'static str,
    pub fx: Fx,
}

pub fn all() -> Vec<Voice> {
    let v = |group, id: &'static str, name, hint, fx: Fx| Voice {
        id, name, hint, group,
        fx: Fx { enabled: id != "naturelle", voice: id.into(), ..fx },
    };
    let d = Fx::default;
    let tune = "Autotune";
    let real = "Voix crédibles";
    let fun = "Personnages";
    let place = "Lieux et appareils";
    vec![
        v(real, "naturelle", "Naturelle", "Ta voix, sans effet", d()),
        v(real, "grave", "Plus grave", "Posée, façon radio de nuit", Fx { pitch: -2.5, formant: -1.5, ..d() }),
        v(real, "aigue", "Plus aiguë", "Légère et claire", Fx { pitch: 4.0, formant: 2.0, ..d() }),
        v(real, "feminine", "Féminine", "Depuis une voix grave", Fx { pitch: 8.0, formant: 3.0, ..d() }),
        v(real, "masculine", "Masculine", "Depuis une voix aiguë", Fx { pitch: -8.0, formant: -3.0, ..d() }),

        v(tune, "tune-doux", "Juste ce qu'il faut", "Corrige sans se faire remarquer", Fx { autotune: true, tune_speed: 35.0, reverb: 12.0, reverb_size: 35.0, ..d() }),
        v(tune, "tune-dur", "Trap", "Notes qui claquent, mineur", Fx { autotune: true, tune_speed: 100.0, scale: Scale::Minor, key: 9, reverb: 18.0, echo: 14.0, echo_time: 300.0, ..d() }),
        v(tune, "tune-star", "Popstar", "Brillant, doublé à l'octave", Fx { autotune: true, tune_speed: 92.0, scale: Scale::Major, formant: 0.8, harmony1: 12.0, harmony_mix: 28.0, reverb: 24.0, ..d() }),
        v(tune, "tune-choeur", "Chœur", "Trois voix en accord", Fx { autotune: true, tune_speed: 85.0, scale: Scale::Pentatonic, key: 9, harmony1: 7.0, harmony2: -5.0, harmony_mix: 65.0, reverb: 35.0, reverb_size: 70.0, ..d() }),
        v(tune, "tune-vocodeur", "Androïde chanteur", "Une seule note, mélodie robot", Fx { robot: 110.0, harmony1: 7.0, harmony2: 12.0, harmony_mix: 60.0, reverb: 18.0, ..d() }),

        v(fun, "robot", "Robot", "Monotone et métallique", Fx { robot: 95.0, ring: 52.0, ring_mix: 22.0, drive: 12.0, ..d() }),
        v(fun, "helium", "Hélium", "Ballon de fête", Fx { pitch: 8.0, formant: 7.0, ..d() }),
        v(fun, "ecureuil", "Écureuil", "Encore plus haut", Fx { pitch: 13.0, formant: 9.0, vibrato: 10.0, ..d() }),
        v(fun, "geant", "Géant", "Lent, large, lourd", Fx { pitch: -7.0, formant: -5.5, reverb: 16.0, ..d() }),
        v(fun, "demon", "Démon", "Plusieurs gorges à la fois", Fx { pitch: -8.0, formant: -5.0, harmony1: -5.0, harmony2: 5.0, harmony_mix: 55.0, drive: 30.0, reverb: 28.0, reverb_size: 75.0, ..d() }),
        v(fun, "alien", "Alien", "Il vient en paix, peut-être", Fx { pitch: 3.0, formant: 4.5, ring: 180.0, ring_mix: 45.0, vibrato: 45.0, echo: 12.0, echo_time: 90.0, ..d() }),
        v(fun, "fantome", "Fantôme", "Tremblant et lointain", Fx { pitch: 2.0, formant: -2.0, vibrato: 65.0, muffle: 25.0, reverb: 75.0, reverb_size: 92.0, ..d() }),

        v(place, "talkie", "Talkie-walkie", "À toi, terminé", Fx { radio: 92.0, drive: 42.0, ..d() }),
        v(place, "telephone", "Téléphone", "Ligne fixe des années 90", Fx { radio: 75.0, drive: 10.0, ..d() }),
        v(place, "megaphone", "Mégaphone", "Pour donner les ordres", Fx { radio: 60.0, drive: 68.0, echo: 16.0, echo_time: 120.0, ..d() }),
        v(place, "cathedrale", "Cathédrale", "Sous la grande nef", Fx { reverb: 62.0, reverb_size: 95.0, ..d() }),
        v(place, "grotte", "Grotte", "Ça répond au fond", Fx { echo: 55.0, echo_time: 380.0, reverb: 30.0, reverb_size: 70.0, ..d() }),
        v(place, "sous-eau", "Sous l'eau", "Bulles non fournies", Fx { muffle: 78.0, vibrato: 30.0, reverb: 22.0, ..d() }),
        v(place, "voisin", "Chez le voisin", "À travers le mur", Fx { muffle: 88.0, reverb: 20.0, reverb_size: 30.0, ..d() }),
    ]
}
