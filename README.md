# Les extensions de Genkano

Le code des extensions officielles que [Genkano](https://github.com/Genkano/genkano) installe depuis son magasin. Chacune a sa version, et sort sans nouvelle version de Genkano.

| Extension | Ce qu'elle relie |
| --- | --- |
| `android-tv` | Les téléviseurs et boîtiers Android TV ou Google TV |
| `apple-tv` | Les Apple TV |
| `cast` | Les appareils Google Cast |
| `eufy` | L'aspirateur d'un compte eufy |
| `hilo` | Les appareils d'un compte Hilo |
| `jura` | Une machine à café Jura, par un relais Bluetooth |
| `remotes` | Un climatiseur, un foyer ou un ventilateur à télécommande infrarouge ou radio, par un [émetteur ESPHome](docs/telecommandes.md) |
| `samsung-tv` | Les téléviseurs Samsung |
| `tuya` | Les appareils d'un compte Smart Life ou Tuya Smart |
| `wyze` | Les prises et les caméras d'un compte Wyze |

Les extensions livrées avec Genkano, comme Zigbee et Matter, restent dans son dépôt, avec les exemples et le [guide](https://github.com/Genkano/genkano/blob/main/extensions/README.md).

## Où est quoi

- `crates` : la logique de chaque extension, sans réseau, et ses essais ;
- `extensions` : le programme WebAssembly et la fiche (`manifest.json`) ;
- `house` : chaque extension dans un vrai Genkano, avec des appareils et des services simulés ;
- `tools/genkano-version` : la version de Genkano où elles sont essayées.

## Essayer

```sh
rustup target add wasm32-wasip2
sh tools/genkano.sh
cargo test --workspace -- --include-ignored
cargo test --workspace --manifest-path extensions/Cargo.toml
```

`tools/genkano.sh` compile Genkano, en quelques minutes la première fois. Pour essayer avec un autre programme, donner son chemin dans `GENKANO`, et dans `GENKANO_SHIPPED` le dossier de ses extensions livrées. Les essais d'eufy et de Tuya demandent Mosquitto. GitHub lance ceux de `house` tous ensemble, avec [cargo-nextest](https://nexte.st) ; la même commande marche ici : `cargo nextest run -p genkano-house --run-ignored all`.

Compiler une extension pour l'installer depuis un fichier, dans l'écran « Extensions » :

```sh
cd extensions/hilo
cargo build --release --target wasm32-wasip2
```

Le programme est dans `extensions/target/wasm32-wasip2/release`.

## Publier

1. Changer `version` dans `manifest.json`, et fusionner.
2. Changer `version` et `commit` dans la fiche de l'extension, dans [le magasin](https://github.com/Genkano/store).

## Licence

MIT ou Apache 2.0, au choix.
