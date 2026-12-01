# Ferrum Browser

[![CI](https://github.com/carrub-py/ferrum/actions/workflows/ci.yml/badge.svg)](https://github.com/carrub-py/ferrum/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/carrub-py/ferrum?label=Release&color=30d158)](https://github.com/carrub-py/ferrum/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-e5e5ea.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078d4.svg)](https://github.com/carrub-py/ferrum/releases/latest)

Navegador web de escritorio para Windows escrito en **Rust** (`tao` + `wry` + **Edge WebView2**), con estética **Apple Obsidian** minimalista en tonos negros puros, protección real de privacidad (`adblock-rust`), sincronización **E2EE Zero-Knowledge** y actualizaciones automáticas verificadas con **SHA-256** desde GitHub Releases.

## Descargar (Windows 10 / 11 x64)

Ve a la página de [**Último Release**](https://github.com/carrub-py/ferrum/releases/latest) y elige tu formato favorito:

1. **Instalador Windows (recomendado):** **`ferrum-browser-setup-x64.exe`** — instala por usuario sin pedir administrador, crea accesos directos, registra en *Aplicaciones predeterminadas* e incluye desinstalador limpio.
2. **Portable (archivo único):** **`ferrum-browser.exe`** (~8 MB) o **`ferrum-browser-windows-x64.zip`** — ejecuta directo sin instalar.
3. **Verificación de integridad opcional:** compara contra **`SHA256SUMS.txt`**:
   ```powershell
   Get-FileHash .\ferrum-browser.exe -Algorithm SHA256
   ```

> **Nota sobre Windows SmartScreen:** al ser un binario open source sin certificado comercial *Code Signing*, Windows puede mostrar *"Windows protegió su PC"* la primera vez. Haz clic en **Más información → Ejecutar de todas formas**.  
> **Requisito:** Microsoft Edge WebView2 Runtime (preinstalado en Windows 11 y la mayoría de Windows 10; el instalador te avisa si falta).

## Características principales

- **Interfaz Apple Obsidian personalizable:** 3 modos de diseño (**Minimalista**, **Compacto 1 fila** y **Vertical estilo Arc**), **6 temas de acento**, **4 estilos de Nueva Pestaña** (incluyendo reloj minimalista), **grupos de pestañas colapsables con color**, botón `+` pegado a la última pestaña, **arrastre hacia abajo para abrir en nueva ventana**, Vista Dividida con divisor arrastrable y panel lateral redimensionable.
- **Marcadores organizados y portables:** carpetas con filtros, edición inline, reordenado por arrastre, importación en 1 clic conservando carpetas desde **Chrome, Edge, Brave, Vivaldi, Opera y Opera GX**, y exportación a HTML estándar.
- **Omnibox inteligente y ultra rápido:** autocompletado en vivo, **calculadora local y conversor de unidades** (`15% de 240`, `100 km a mi`, `32 c a f`, `2 gb to mb`), filtros instantáneos (`@tabs`, `@bm`, `@hist`), search bangs integrados (`!yt`, `!gh`, `!w`, `!mdn`, `!rs`, `!npm`, `!tr`, `!r`, `!maps`, `!amz`) y atajos personalizados.
- **Perfiles independientes + Espacios aislados:** crea perfiles 100 % separados (*Personal, Trabajo, Gaming* o propios) con marcadores, historial, cookies, ajustes y bóveda cifrada independientes, ventanas simultáneas (`--profile=<id>`) y accesos directos propios en el Escritorio; además de Espacios con contenedores aislados (`Ctrl+Alt+1..9`) y pestañas privadas (Incógnito).
- **Escudo de Seguridad nativo (`adblock-rust` + URLhaus) + Gráfica de Privacidad + Modo Twitch Discreto:** incluye **resumen y gráfica histórica de 7 días** (bloqueos diarios, desglose por categoría, Top dominios bloqueados y tiempo/datos ahorrados), **Modo Twitch Discreto** (mini-pantalla en esquina + auto-silencio durante anuncios de Twitch), bloqueador nativo de popups, prevención de rastreo WebView2, alerta **anti-phishing IDN (Punycode)**, inspector de cookies individuales, selector visual de elementos (`Alt+E`), limpieza de `utm_*`/`fbclid`/`gclid` y HTTPS-Only.
- **Modo Lectura con voz (`Alt+R`):** lectura sin distracciones con barra de progreso, contador de palabras, temas Negro/Sepia/Claro y botón **Escuchar (TTS)**.
- **Bajo consumo de RAM + Monitor (`Shift+Esc`):** origen UI unificado (`--process-per-site`), vistas opcionales bajo demanda, suspensión suave (`TrySuspend`/`Resume` instantáneo) y telemetría real de memoria privada (`PrivateWorkingSetSize`).
- **Bóveda de contraseñas local cifrada:** cifrado **Argon2id + AES-256-GCM** 100 % en disco, autocompletado bajo demanda (`Ctrl+Shift+L`), importación/exportación CSV (Chrome/Edge/Brave/Bitwarden), borrado seguro en RAM (`zeroize`), auto-bloqueo por inactividad y limpieza automática del portapapeles a los 30 s.
- **Sincronización E2EE Zero-Knowledge automática + Respaldos locales:** respaldos cifrados `.ferrum-backup` en disco/OneDrive **y sincronización automática en segundo plano vía GitHub Gist privado** (auto-pull al abrir + auto-push inteligente tras editar marcadores/notas/bóveda/ajustes; cifrado local Argon2id + AES-256-GCM y credenciales protegidas en disco con **Windows DPAPI**).
- **Actualizaciones automáticas SHA-256 + Recuperación ante fallos:** comprueba nuevos releases en GitHub, verifica el hash `SHA-256` antes de actualizar y recupera sesiones de forma segura en modo hibernado tras cierres inesperados.

## Atajos de teclado

| Atajo | Acción |
| --- | --- |
| `Ctrl+T` / `Ctrl+W` | Nueva pestaña / Cerrar pestaña |
| `Ctrl+Shift+T` | Reabrir pestaña cerrada |
| `Ctrl+N` / `Ctrl+Shift+M` | Nueva ventana / Mover pestaña a nueva ventana |
| `Ctrl+Shift+N` | Nueva pestaña privada (Incógnito) |
| `Ctrl+Alt+1..9` | Cambiar de Espacio de trabajo |
| `Ctrl+L` / `Alt+D` / `Ctrl+Shift+L` | Enfocar barra / Autocompletar contraseña |
| `Ctrl+K` / `Shift+Esc` | Paleta de comandos (`↑↓ Enter`) / Monitor de pestañas y RAM |
| `Ctrl+\` | Activar o cerrar Vista Dividida |
| `Alt+E` | Selector visual de elementos (Escudo) |
| `Alt+R` / `Alt+Shift+D` / `Alt+P` | Modo Lectura / Oscuro OLED / Picture-in-Picture |
| `Ctrl+R` / `Ctrl+Shift+R` | Recargar / Recargar ignorando caché |
| `Ctrl+Shift+S` / `Ctrl+Shift+C` | Captura PNG / Copiar URL limpia |
| `Ctrl+H` / `Ctrl+J` / `Ctrl+F` (`F3`) | Historial / Descargas / Buscar en página |

## Compilar desde el código fuente

Requiere [Rust](https://rustup.rs/) (edición 2024) en Windows 10/11:

```powershell
git clone https://github.com/carrub-py/ferrum.git
cd ferrum
cargo build --release
.\target\release\ferrum-browser.exe
```

### Publicar una nueva versión en GitHub (Release automático)

1. Actualiza `version` en `Cargo.toml` y `CHANGELOG.md`.
2. Haz commit y sube una etiqueta `v*`:
   ```powershell
   git tag -a v0.9.0 -m "Ferrum Browser v0.9.0"
   git push origin main --tags
   ```
3. **GitHub Actions** compilará automáticamente `ferrum-browser.exe`, el portable `ferrum-browser-windows-x64.zip`, el instalador `ferrum-browser-setup-x64.exe` y `SHA256SUMS.txt`, publicando el Release para descarga directa y actualización automática de todos los usuarios.

## Licencia

Distribuido bajo licencia **MIT**. Consulta [LICENSE](LICENSE) y [CHANGELOG.md](CHANGELOG.md).
