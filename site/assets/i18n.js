// The French texts of the page. The English ones are in index.html itself, so the page
// reads in English without scripts. Keys are the elements' data-i18n attributes.
window.LIGHTDECK_FR = {
  "title": "LightDeck : un contrôleur de bureau pour les lumières Hue",
  "description": "LightDeck est un contrôleur de bureau natif pour les lumières Philips Hue, sous Windows et Linux. Il parle au bridge sur le réseau local uniquement : ni compte, ni cloud.",

  "nav.features": "Fonctionnalités",
  "nav.download": "Télécharger",

  "hero.eyebrow": "Windows et Linux · libre et gratuit",
  "hero.title": "Vos lumières, <span class=\"lit\">à portée de bureau</span>.",
  "hero.lead": "LightDeck est un contrôleur natif pour les lumières Philips Hue. Il parle directement à votre bridge sur le réseau local : ni compte, ni cloud, et une réponse dès que vous bougez un curseur.",
  "cta.windows": "Télécharger pour Windows",
  "cta.linux": "Télécharger pour Linux",
  "cta.all": "tous les fichiers et leurs sommes de contrôle",
  "theme.dark": "Sombre",
  "theme.light": "Clair",
  "theme.note": "Les captures suivent le thème et la langue choisis.",

  "strip.local.b": "Local uniquement",
  "strip.local": "API locale Hue (CLIP v2)",
  "strip.native.b": "Natif",
  "strip.native": "Rust et Slint, léger et rapide",
  "strip.os.b": "Windows et Linux",
  "strip.os": "MSI, AppImage, archives",
  "strip.lang.b": "Français et anglais",
  "strip.lang": "suit votre système",

  "features.title": "Tout ce que fait votre bridge, dans une seule fenêtre",

  "f.pair.k": "Découverte et appairage",
  "f.pair.h": "Trouvé sur le réseau, appairé d'un appui",
  "f.pair.p": "LightDeck cherche les bridges sur votre réseau local, ou prend l'adresse que vous tapez. Il vérifie le certificat du bridge, puis attend que vous appuyiez sur son bouton.",
  "f.pair.l1": "Certificat signé pour le bridge, ou empreinte acceptée une fois pour toutes",
  "f.pair.l2": "Clés gardées dans le trousseau du système (Gestionnaire d'identification Windows, Secret Service)",

  "f.multi.k": "Plusieurs bridges",
  "f.multi.h": "Une maison, deux bridges, une seule app",
  "f.multi.p": "Ajoutez autant de bridges que vous en avez et passez de l'un à l'autre dans les Réglages. LightDeck reste connecté, retrouve un bridge qui a changé d'adresse et dit clairement quand l'un ne répond plus.",

  "f.rooms.k": "Pièces et zones",
  "f.rooms.h": "Chaque pièce d'un coup d'œil",
  "f.rooms.p": "Allumez et éteignez une pièce ou une zone, réglez sa luminosité, ouvrez-la pour régler chaque lampe. Créez, renommez et supprimez pièces et zones, et faites glisser une lampe de l'une à l'autre.",
  "f.rooms.l1": "Chaque commande réagit tout de suite, le bridge confirme ensuite",
  "f.rooms.l2": "Les lampes qui ne répondent pas sont signalées",

  "f.colour.k": "Couleur, blanc et effets",
  "f.colour.h": "La roue des couleurs, dans le gamut de chaque lampe",
  "f.colour.p": "Choisissez une couleur sur la roue, parmi celles que la lampe sait rendre ; un blanc, du plus chaud au plus froid, ou un effet comme bougie, feu ou scintillement.",

  "f.scenes.k": "Scènes",
  "f.scenes.h": "Des scènes fixes ou vivantes",
  "f.scenes.p": "Affichez une scène d'un clic, ou en palette dynamique à la vitesse voulue. Capturez-en une depuis les lampes d'une pièce, modifiez-la lampe par lampe, copiez-la et mettez vos favorites en tête.",

  "f.devices.k": "Appareils",
  "f.devices.h": "Chaque lampe, interrupteur et capteur",
  "f.devices.p": "Voyez chaque appareil avec son firmware, sa pile et son état. Faites clignoter une lampe pour la trouver, nommez-la, placez-la dans une pièce ou retirez-la, et cherchez de nouvelles lampes, aussi par numéro de série.",

  "f.auto.k": "Automatisations",
  "f.auto.h": "Réveil, coucher, horaires",
  "f.auto.p": "Créez et modifiez réveils, couchers, minuteurs et horaires, réglez celles des détecteurs de mouvement, activez-les ou non. Elles tournent dans le bridge, même LightDeck fermé.",

  "c.tray.h": "Zone de notification",
  "c.tray.p": "Sous Windows, une icône près de l'horloge allume et éteint vos pièces et scènes favorites sans ouvrir la fenêtre.",
  "c.login.h": "Lancement à l'ouverture de session",
  "c.login.p": "Si vous le voulez, LightDeck démarre avec votre session, discrètement, et un seul exemplaire tourne à la fois.",
  "c.update.h": "Mises à jour intégrées",
  "c.update.p": "LightDeck cherche une nouvelle version au démarrage, la télécharge et vérifie sa somme de contrôle avant de l'installer. Cela peut se désactiver.",
  "c.theme.h": "Sombre et clair",
  "c.theme.p": "Deux thèmes avec le même relief, selon votre système ou votre choix ; le français et l'anglais de même.",
  "c.private.h": "Respect de la vie privée",
  "c.private.p": "Ni compte ni télémétrie. Son seul accès à internet est la recherche de mises à jour.",
  "c.open.h": "Open source",
  "c.open.p": "MIT ou Apache 2.0. Le code, le plan et chaque version sont sur GitHub.",

  "dl.title": "Télécharger",
  "dl.sub": "Dernière version :",
  "dl.msi": "Installeur",
  "dl.zip": "Portable",
  "dl.tar": "Archive",
  "dl.win.note": "Pour Windows 64 bits. Les programmes ne sont pas encore signés : SmartScreen avertit au premier lancement (« Informations complémentaires », puis « Exécuter quand même »).",
  "dl.linux.note": "Rendez l'AppImage exécutable et lancez-la. Arch Linux : un PKGBUILD est dans le dépôt.",
  "dl.src": "code source",
  "dl.changes": "nouveautés",

  "foot.by": "par Zovelik · MIT ou Apache 2.0",
  "foot.legal": "LightDeck est un projet indépendant, ni affilié à Signify, ni approuvé ou soutenu par Signify. Philips et Hue sont des marques de Signify, citées ici seulement pour dire avec quelles lumières LightDeck fonctionne.",

  "alt.rooms": "La page des pièces de LightDeck",
  "alt.search": "Bridges trouvés sur le réseau",
  "alt.press": "En attente de l'appui sur le bouton du bridge",
  "alt.bridges": "Deux bridges dans les Réglages",
  "alt.room": "Une pièce et ses lampes",
  "alt.colour": "La roue des couleurs d'une lampe",
  "alt.scene": "Modifier une scène et sa palette dynamique",
  "alt.devices": "Les appareils du bridge, pendant une recherche",
  "alt.automation": "Modifier un réveil"
};
