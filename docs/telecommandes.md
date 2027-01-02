# Commander un appareil à télécommande

L'extension « Télécommandes » apprend les touches d'une télécommande infrarouge ou radio, et les rejoue. Elle ne connaît aucune marque : un climatiseur mural, un foyer électrique ou un ventilateur de plafond se commandent de la même façon.

## L'émetteur

Il faut un ESP32 avec une DEL infrarouge, et un module CC1101 pour la radio. [`emetteur.yaml`](emetteur.yaml) est son programme ESPHome, écrit pour le LilyGO T-Embed CC1101. Les étapes sont au début du fichier. Ajoute-le ensuite dans « Appareils », comme tout appareil ESPHome.

- L'infrarouge ne traverse pas les murs : l'émetteur doit voir l'appareil, à quelques mètres.
- La radio va de 300 à 350 MHz environ, et de 387 à 464 MHz. Bien des ventilateurs de plafond d'Amérique du Nord sont à 303,875 MHz plutôt qu'à 433,92 MHz.

Un autre appareil ESPHome convient aussi, avec `infrared` ou `radio_frequency`. Sans l'action `listen_radio`, il n'apprend que la fréquence de son programme.

## Apprendre les touches

1. Sur la fiche de l'émetteur, choisis le genre d'appareil, écris son nom, puis « Ajouter cet appareil ».
2. Sur la fiche du nouvel appareil, dans l'onglet « Apprendre », choisis une touche, puis « Apprendre cette touche ».
3. Presse-la vers l'émetteur. Une touche radio se tient 6 secondes, le temps d'essayer chaque fréquence, puis se presse une seconde fois.
4. Essaie-la dans l'onglet « Touches apprises ».

Chaque touche d'un climatiseur envoie tous ses réglages à la fois. Ajoute donc une touche par réglage utile, comme « Froid 22 » : règle la télécommande un degré à côté, puis presse le bouton qui mène à 22. N'y mets pas de minuterie : elle serait rejouée aussi.

Le bouton marche/arrêt d'un climatiseur envoie le plus souvent deux signaux différents. Apprends « Allumer » quand la télécommande affiche l'arrêt, puis « Éteindre » quand elle affiche la marche, et laisse « même touche » de côté.

## Ses limites

- Ces appareils ne répondent pas. Genkano montre le dernier ordre envoyé. Si la même touche allume et éteint, et que l'état est faux, « L'état affiché est faux » le corrige sans rien envoyer.
- L'émetteur entend aussi la vraie télécommande infrarouge, si elle est à sa portée, et l'état suit. La radio n'est écoutée que pendant l'apprentissage.
- Une touche qui change de code à chaque appui (code tournant) ne peut pas être copiée : l'extension le dit.
