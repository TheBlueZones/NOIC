# NOIC

[English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Français](README.fr.md) ·
[日本語](README.ja.md) · [한국어](README.ko.md)

Empieza una tarea en la terminal y retómala en la aplicación de escritorio. Si los archivos cambian
después de una prueba, NOIC permite comparar el estado actual con el que se probó.

## Prueba sin cuenta

Necesitas [uv](https://docs.astral.sh/uv/), Git y Bash en macOS o Linux. La primera ejecución descarga
Python y sus dependencias. La demostración usa respuestas predefinidas y solo se conecta al equipo local.

```sh
git clone --branch noic-v0.3.0 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

Un pedido de exactamente 100 ¥ debería tener envío gratuito. La primera prueba falla, se corrige la condición
y pasan las tres pruebas. Después cambia la tarifa y falla la prueba de 99 ¥. Si la última línea empieza por
`PASS`, la demostración se completó. Se eliminan los archivos temporales.

## Uso en un proyecto

**Los comandos se ejecutan con tus permisos y sin pedir confirmación para cada uno.**
Las solicitudes se envían al proveedor que elijas. Lee la [guía de seguridad](docs/security.md).
Usa una máquina virtual o un contenedor para proyectos de origen desconocido.

```sh
uv tool install --python 3.12 .
noic login
cd /path/to/your/project
noic --live
```

Después del primer mensaje, abre la misma sesión en la aplicación o con `noic web`. No compartas la URL.
La [aplicación nativa](native/README.md) está en chino. Para Apple Silicon se requiere macOS 13 o posterior.
En el borrador de cada versión figuran el tipo de firma y el estado de la certificación de Apple.
Consulta los [avisos](native/NOTICE.md).

NOIC es una bifurcación independiente de [Microsoft FreeHand][upstream]. Guarda los datos en `~/.noic`.
[Licencia MIT](LICENSE) · [Documentación](docs/usage.md)

[upstream]: https://github.com/microsoft/FreeHand/blob/a5e3ebefb17393649549ff855551e4fd74bccadc/README.es.md
