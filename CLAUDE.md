# Extensions de Genkano

- Code et identifiants en anglais ; documentation, messages et commits en français.
- `unwrap` et `expect` seulement dans les tests ; `unsafe` interdit dans `crates`.
- Une extension ne demande jamais de changer Genkano pour elle seule. S'il lui manque quelque chose, l'ajouter à l'interface de Genkano d'une façon générale, puis demander cette interface par `needs` dans la fiche.
- La logique d'une extension est dans `crates`, sans réseau. `extensions` ne fait que la relier au kit. L'extension ne joint le réseau que par Genkano.
- L'étiquette de Genkano est écrite dans `Cargo.toml`, `extensions/Cargo.toml` et `tools/genkano-version` : changer les trois ensemble, avec les deux `Cargo.lock`.
- Un changement dans une extension, ou dans le crate qui porte sa logique, change `version` dans son `manifest.json`, puis `version` et `commit` dans sa fiche du magasin (`Genkano/store`), sinon il n'est pas publié.
- Traductions : dans `translations` de la fiche, seulement quand `tools/genkano-version` du magasin suit une version qui les connaît (après la 0.7.0). Avant, la maison refuserait le programme. Les textes anglais des extensions d'avant ce dépôt sont encore dans `phrases.ts` de Genkano.
- Un mot de passe, un jeton, une clé ou un code n'apparaît jamais dans le journal.
- Google Cast, Android TV, Samsung TV et Apple TV joignent les appareils ajoutés un par un, avec la permission `local`. Leur logique est un `Controller` de `genkano-link`. Le code affiché par un appareil n'est ni gardé, ni écrit dans le journal, comme le jeton d'un téléviseur Samsung et les clés d'une Apple TV. Une connexion sans chiffrement est réservée aux ports `clear`, sans secret, et au port `announced`, où l'extension chiffre et vérifie elle-même qui répond.
- Hilo : permission `account`. Genkano mène la connexion et garde le jeton, l'extension ne le voit jamais.
- Jura : permission `bluetooth`, par un relais ESPHome déjà ajouté. Un échange Bluetooth à la fois (`radio.rs`). La file (`queue.rs`) attend la tasse entre deux cafés, sauf dans une recette « même tasse », et ne relance jamais seule un café dont elle ne connaît pas la fin. Un café ou un entretien ne se commande qu'avec ce que la carte (`menu.rs`) connaît : une autre machine que la Z8 demande sa propre carte.
- Télécommandes (`remotes`) : aucun code de marque, seulement des durées apprises. La radio n'est écoutée que pendant un apprentissage, par l'action `listen_radio` de `docs/emetteur.yaml` : hors de là, elle remplirait le réseau de bruit. L'état est supposé, jamais confirmé par l'appareil : une touche qui allume et éteint ne part que si l'état change.
- Tuya : compte relié par un code QR (`account.rs`), demandes signées et chiffrées (`seal.rs`) vers les seuls domaines de `DOMAINS`, les mêmes que dans la fiche. Une serrure ou une porte de garage Tuya ne se commande jamais (`CLOSED` dans `device.rs`).
- Wyze : Genkano porte les messages du navigateur, et l'extension les traduit pour son service (`signal.rs`). L'image va de la caméra au navigateur, et rien n'est gardé.
- eufy : interface non officielle, celle de l'application. Le mot de passe sert une seule fois et n'est pas gardé. Le seul courtier accepté est chez `anker.com`. `driver.rs` tient ensemble le compte, la connexion et les aspirateurs.
- Avant de pousser : `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, et de même avec `--manifest-path extensions/Cargo.toml`. Les essais dans une vraie maison : voir `README.md`.
