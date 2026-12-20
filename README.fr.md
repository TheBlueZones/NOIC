# NOIC

[English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Français](README.fr.md) ·
[日本語](README.ja.md) · [한국어](README.ko.md)

Commencez une tâche dans le terminal et reprenez-la dans l’application de bureau. Si les fichiers changent
après les tests, NOIC permet de les comparer à la version utilisée au début des tests.

## Essai sans compte

Sur macOS ou Linux, installez [uv](https://docs.astral.sh/uv/), Git et Bash. Au premier lancement,
uv télécharge Python et ses dépendances. La démo utilise des réponses prédéfinies et des connexions locales.

```sh
git clone --branch noic-v0.3.1 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

La livraison devrait être gratuite dès 100 ¥. Le test échoue pour une commande de 100 ¥ exactement.
Après correction, les trois tests passent. Un changement de tarif fait ensuite échouer le test à 99 ¥.
La dernière ligne commence par `PASS` si le scénario se déroule comme prévu. Les fichiers temporaires
sont supprimés à la fin.

## Utilisation dans un projet

**Les commandes s’exécutent avec vos droits, sans demande de confirmation pour chaque commande.**
Les requêtes sont envoyées au fournisseur choisi. Consultez le [guide de sécurité](docs/security.md).
Pour les projets de provenance inconnue, utilisez une machine virtuelle ou un conteneur.

```sh
uv tool install --python 3.12 .
noic login
cd /path/to/your/project
noic --live
```

Après le premier message, ouvrez la même session dans l’application ou avec `noic web`. Gardez l’URL privée.
L’[application native](native/README.md) est en chinois. La version pour puce Apple nécessite macOS 13 ou ultérieur.
Le brouillon de chaque version indique le type de signature et le statut de la notarisation par Apple.
Consultez les [mentions légales](native/NOTICE.md).

NOIC est un projet indépendant dérivé de [Microsoft FreeHand][upstream]. Les données sont dans `~/.noic`.
[Licence MIT](LICENSE) · [Documentation](docs/usage.md)

[upstream]: https://github.com/microsoft/FreeHand/blob/a5e3ebefb17393649549ff855551e4fd74bccadc/README.fr.md
