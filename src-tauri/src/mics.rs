//! Reconnaissance du modèle de micro et réglages de départ adaptés.
use rustavox_dsp::Params;
use serde::Serialize;

#[derive(Clone, Serialize)]
pub struct Mic {
    pub model: &'static str,
    pub kind: &'static str,
    pub advice: &'static str,
    #[serde(skip)]
    tweak: [f32; 6], // coupe-bas, graves, bas-médiums, présence, air, dé-esseur
}

const STATIC: &str = "Statique de bureau";
const DYN: &str = "Dynamique de studio";
const HEAD: &str = "Micro-casque";
const LAPTOP: &str = "Micro intégré";

const COND: [f32; 6] = [85.0, 0.5, -2.5, 2.0, 1.5, 40.0];
const DYNA: [f32; 6] = [75.0, 0.0, -2.0, 3.5, 3.5, 25.0];
const HEADSET: [f32; 6] = [100.0, 2.5, -1.5, 1.5, 3.0, 35.0];
const SMALL: [f32; 6] = [120.0, 3.5, -3.0, 2.5, 3.0, 30.0];

const YETI: &str = "Parle face au logo, à 15 cm, en mode cardioïde. Baisse la molette de gain : Rustavox remonte le niveau sans le souffle.";
const NEAR: &str = "Approche-toi : à une main de distance, la voix gagne en corps et la pièce s'entend moins.";
const DYN_TIP: &str = "Ce type de micro demande de parler près, à moins de 10 cm. Si le niveau est faible, monte le volume ici.";
const HEAD_TIP: &str = "Place la perche au coin de la bouche, pas devant, pour éviter les souffles.";

/// (fragment du nom, modèle, type, conseil, réglages) ; le premier qui correspond gagne.
#[rustfmt::skip]
const KNOWN: &[(&str, &str, &str, &str, [f32; 6])] = &[
    ("yeti nano", "Blue Yeti Nano", STATIC, YETI, COND),
    ("yeti x", "Blue Yeti X", STATIC, YETI, COND),
    ("yeti orb", "Logitech Yeti Orb", STATIC, NEAR, COND),
    ("yeti gx", "Logitech Yeti GX", DYN, DYN_TIP, DYNA),
    ("yeti", "Blue Yeti", STATIC, YETI, COND),
    ("snowball", "Blue Snowball", STATIC, NEAR, COND),
    ("quadcast", "HyperX QuadCast", STATIC, NEAR, COND),
    ("solocast", "HyperX SoloCast", STATIC, NEAR, COND),
    ("duocast", "HyperX DuoCast", STATIC, NEAR, COND),
    ("seiren", "Razer Seiren", STATIC, NEAR, COND),
    ("wave:", "Elgato Wave", STATIC, NEAR, COND),
    ("elgato wave", "Elgato Wave", STATIC, NEAR, COND),
    ("at2020", "Audio-Technica AT2020", STATIC, NEAR, COND),
    ("at2005", "Audio-Technica AT2005", DYN, DYN_TIP, DYNA),
    ("nt-usb", "RØDE NT-USB", STATIC, NEAR, COND),
    ("podmic", "RØDE PodMic", DYN, DYN_TIP, DYNA),
    ("rode", "RØDE", STATIC, NEAR, COND),
    ("mv7", "Shure MV7", DYN, DYN_TIP, DYNA),
    ("shure", "Shure", DYN, DYN_TIP, DYNA),
    ("samson q2u", "Samson Q2U", DYN, DYN_TIP, DYNA),
    ("fifine", "Fifine", STATIC, NEAR, COND),
    ("maono", "Maono", STATIC, NEAR, COND),
    ("trust", "Trust", STATIC, NEAR, COND),
    ("focusrite", "Interface Focusrite", "Interface audio", NEAR, COND),
    ("scarlett", "Interface Focusrite Scarlett", "Interface audio", NEAR, COND),
    ("goxlr", "GoXLR", "Interface audio", "Désactive le noise gate du GoXLR : deux coupures à la suite hachent la voix.", DYNA),
    ("arctis", "SteelSeries Arctis", HEAD, HEAD_TIP, HEADSET),
    ("cloud", "HyperX Cloud", HEAD, HEAD_TIP, HEADSET),
    ("g pro", "Logitech G PRO", HEAD, HEAD_TIP, HEADSET),
    ("g733", "Logitech G733", HEAD, HEAD_TIP, HEADSET),
    ("blackshark", "Razer BlackShark", HEAD, HEAD_TIP, HEADSET),
    ("kraken", "Razer Kraken", HEAD, HEAD_TIP, HEADSET),
    ("corsair", "Casque Corsair", HEAD, HEAD_TIP, HEADSET),
    ("dualsense", "Manette DualSense", LAPTOP, "Le micro de la manette capte surtout les boutons. Un casque fera beaucoup mieux.", SMALL),
    ("airpods", "AirPods", HEAD, "En Bluetooth, la qualité du micro est limitée par Windows. Un micro USB sera plus net.", HEADSET),
    ("webcam", "Webcam", LAPTOP, NEAR, SMALL),
    ("c920", "Logitech C920", LAPTOP, NEAR, SMALL),
    ("array", "Micro de l'ordinateur", LAPTOP, NEAR, SMALL),
    ("réseau de microphones", "Micro de l'ordinateur", LAPTOP, NEAR, SMALL),
    ("headset", "Micro-casque", HEAD, HEAD_TIP, HEADSET),
    ("casque", "Micro-casque", HEAD, HEAD_TIP, HEADSET),
];

pub fn detect(name: &str) -> Option<Mic> {
    let n = name.to_lowercase();
    KNOWN.iter().find(|k| n.contains(k.0)).map(|&(_, model, kind, advice, tweak)| Mic { model, kind, advice, tweak })
}

impl Mic {
    pub fn apply(&self, p: &mut Params) {
        [p.low_cut, p.bass, p.mud, p.presence, p.air, p.deess] = self.tweak;
    }
}

#[test]
fn reconnait_les_micros() {
    assert_eq!(detect("Microphone (Yeti Classic)").unwrap().model, "Blue Yeti");
    assert_eq!(detect("Microphone (Yeti Nano)").unwrap().model, "Blue Yeti Nano");
    assert!(detect("Microphone (Truc inconnu)").is_none());
}
