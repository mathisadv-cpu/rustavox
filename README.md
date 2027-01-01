# Rustavox

Un micro propre pour Discord et tous les jeux, sous Windows. Écrit en Rust.

![Rustavox](docs/apercu.png)

Rustavox écoute ton micro, retire le bruit, améliore la voix, puis envoie le résultat dans un micro virtuel. Tu choisis ce micro une fois dans Discord et dans tes jeux. Ton vrai micro n'est jamais modifié.

## Installer

1. Télécharge `Rustavox_x.y.z_x64-setup.exe` dans [la dernière version](https://github.com/mathisadv-cpu/rustavox/releases/latest).
2. Lance-le. L'installateur n'est pas signé par un certificat payant : Windows SmartScreen peut afficher un avertissement (« Informations complémentaires », puis « Exécuter quand même »).
3. Ouvre Rustavox. En bas à gauche, il indique le micro à choisir dans tes applications.

Il faut un câble audio virtuel. Si Steam a installé le « Steam Streaming Microphone », Rustavox s'en sert. Sinon, il propose [VB-CABLE](https://vb-audio.com/Cable/), gratuit.

Dans Discord, désactive Krisp, l'annulation d'écho et le contrôle automatique du gain : Rustavox s'en charge.

## Ce qu'il fait

- **Anti-bruit** : DeepFilterNet3 (maximal) ou RNNoise (léger), et silence complet entre les phrases.
- **Réglage automatique** en dix secondes, d'après ta pièce et ta voix.
- **Timbre** : égaliseur, niveau constant, netteté, densité, chaleur, adoucissement des « s ».
- **Volume** de 0 à 200 %, avec un limiteur qui empêche la saturation.
- **24 voix** et un autotune réglable : tonalité, gamme, dureté, voix ajoutées.
- **Essai en boucle** : enregistre six secondes et règle en t'écoutant, avec comparaison avant/après.
- Reconnaissance du modèle de micro, profils, raccourcis clavier, zone de notification, mises à jour automatiques et signées.

Le son reste sur ton PC. La seule connexion sert à chercher les mises à jour sur GitHub.

## Retard ajouté

Environ 90 ms avec l'anti-bruit maximal, 70 ms en mode léger, et 32 ms de plus quand une voix change la hauteur. La valeur estimée est affichée dans Options.

## Compiler

```
cargo test --release --workspace --features tauri/custom-protocol
npx @tauri-apps/cli@2 build
```

Publier une version : changer `version` dans `src-tauri/Cargo.toml`, puis pousser une étiquette `vX.Y.Z`.

## Licences

Rustavox est sous licence MIT. Il utilise [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) (MIT/Apache 2.0), [nnnoiseless](https://github.com/jneem/nnnoiseless) (BSD) et les polices Bricolage Grotesque et Hanken Grotesk (OFL).
