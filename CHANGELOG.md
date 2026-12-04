# Changelog — Ferrum Browser

Todos los cambios notables de **Ferrum Browser** se documentan en este archivo.

## [0.9.1] — 2026-12-04

### Compatibilidad Web (X / Twitter, Tailwind CSS v4, OAuth y Service Workers)
- **Corrección de pantalla negra en X (`x.com`) y aplicaciones Tailwind CSS v4:** se eliminaron los selectores comodín amplios (`[class*="cookie-banner" i]`, `[class*="cookie-consent" i]`, `[class*="gdpr-banner" i]` y `.sp-message-open`) de `COOKIE_BANNER_CSS` que ocultaban contenedores raíz con variables CSS (`--x-cookie-banner-clearance`), y se endureció `is_safe_css_selector` para rechazar selectores que apunten a `html`, `body`, `#root`/`#react-root` o pseudo-selectores procedimentales no-CSS (`:has-text(...)`, `:-abp-...`).
- **Inicio de sesión OAuth / SSO intacto (`window.opener`):** `NewWindowRequested` ahora conserva ventanas popup nativas para flujos iniciados por el usuario con dimensiones/posición (`window.open`), `about:blank` o proveedores OAuth (Google, Apple, Microsoft, Twitch, etc.), manteniendo el bloqueo de popups automáticos y abriendo enlaces `target="_blank"` en nuevas pestañas.
- **Enlaces salientes, dominios hermanos y Service Workers:** se removieron `t.co`, `app.link`, `graph.facebook.com`, `hubspot.com`, `intercom.io` y `drift.com` raíz de bloqueos globales, se añadieron grupos first-party hermanos (`x.com` / `twitter.com` / `twimg.com` / `t.co`, Meta, Google/YouTube, Microsoft, Twitch y Reddit), se evitó bloquear navegaciones de documento principal por listas de trackers, se mapeó `FETCH` a `"xmlhttprequest"` para respetar excepciones `@@...$xmlhttprequest` en `adblock-rust`, y se acotó la intercepción de red a `DOCUMENT` para no frenar Service Workers modernos.

## [0.9.0] — 2026-12-01

### Auditoría Integral de Seguridad, Rendimiento, Memoria y UX
- **Blindaje de Seguridad IPC y Aislamiento de Orígenes:**
  - **Prevención de XSS/RCE en `newtab` y descargas:** escapado estricto de `<`, `>`, `&`, `\u2028` y `\u2029` al inyectar datos iniciales en `<script>` y resolución de `OpenDownload` / `RevealDownload` exclusivamente por ID interno verificado en memoria (nunca rutas arbitrarias por IPC).
  - **Puente por pestaña a prueba de manipulación:** nonce criptográfico individual de 128 bits por pestaña, captura temprana de `window.ipc.postMessage` antes de cualquier script web, derivación estricta del `host` desde Rust (`host_cell`), validación anti-inyección de selectores CSS cosméticos y bloqueo de `data:image/svg+xml` / esquemas ofuscados.
  - **Bóveda y autocompletado endurecidos (PSL + HTTPS + OWASP CSV):** coincidencia de credenciales basada en la **Mozilla Public Suffix List (`psl`)** (evita fugas entre subdominios multi-tenant como `github.io` o `pages.dev`), exigencia de HTTPS (o `localhost`) antes de inyectar contraseñas mediante IIFE efímera sin globales, rotación automática de contraseñas existentes, sanitización contra inyección de fórmulas CSV y limpieza `zeroize` en respaldos y portapapeles.
- **Memoria Win32, Portapapeles Seguro y Hooks COM Nativos:**
  - **Portapapeles blindado (`GlobalSize` + Exclusión `Win+V`/Cloud):** corrección de lectura fuera de límites (`GlobalSize`), liberación garantizada (`GlobalFree`) y exclusión automática de contraseñas copiadas del Historial del Portapapeles de Windows (`Win+V`) y sincronización en la nube.
  - **Permisos nativos por sitio + Cámara/Micrófono independientes:** hook COM nativo `ICoreWebView2::add_PermissionRequested` por origen (`SetSavesInProfile(false)`) con selectores por sitio desde el candado de la barra y separación de **Cámara** y **Micrófono**.
  - **Bloqueos de instancia a nivel de kernel (`.instance.oslock`):** archivo con `share_mode(0)` liberado automáticamente por Windows ante cierres forzosos, protección contra borrado de perfiles abiertos en otra ventana, límite de lectura TCP anti-DoS (32 KiB) y verificación de PID vivo (`STILL_ACTIVE`) en sesiones multiventana (`--new-window`).
- **Rendimiento de IPC, Red y Motor de Búsqueda en Página:**
  - **Separación `ChromeState` (~3 KB) vs `UiState` del panel:** la barra superior y la barra vertical ya no serializan historial, notas, analíticas ni userscripts en cada evento; `RequestBlocked` y progreso de descargas aplican throttling inteligente.
  - **Descarga completa de EasyList (~22 MB):** ampliación del límite de cuerpo HTTP en `ureq 3.5` (antes truncaba silenciosamente listas > 10 MiB), detección de terceros con `psl`, importación por lotes `O(N)` de marcadores (incluyendo `Profile 1..8` de navegadores Chromium) y medición real de RAM en procesos WebView2 AppContainer (`PROCESS_QUERY_LIMITED_INFORMATION`).
  - **Búsqueda en página sin mutar el DOM (`CSS.highlights`):** resaltado nativo con la API `Highlight` de Chromium para no romper aplicaciones React/Next/Vue, y Modo Lectura / tarjeta Twitch compatibles con sitios con CSP `TrustedHTML`.
- **Teclados en Español/LatAm, Vista Dividida y Pulido Nativo Windows 11:**
  - **Soporte completo para `AltGr` (`@`, `#`, `|`, `~`, `\`, `{`, `}`):** detección de `VK_RMENU` para no interceptar combinaciones `AltGr`, nuevos atajos estándar (`Alt+D` / `F6` barra, `Alt+Shift+D` OLED, `Ctrl+Shift+R` / `Ctrl+F5` recarga sin caché, `F3` / `Ctrl+G` buscar siguiente, `Ctrl+PgUp/PgDn`, `Esc` cierra panel y botones laterales del ratón Atrás/Adelante).
  - **Correcciones en Vista Dividida y Contenedores:** promoción limpia de la pestaña secundaria al cerrar la principal, pantalla completa HTML5 funcional en ambos paneles, captura de puntero (`setPointerCapture`) al arrastrar divisores, re-aislamiento inmediato al mover pestañas entre Espacios y limpieza multi-contenedor.
  - **Manifiesto Win32 incrustado y binario LTO:** `PerMonitorV2` DPI, `SegmentHeap`, `longPathAware`, `ComCtl32 v6`, selección nativa en Explorer (`SHOpenFolderAndSelectItems`), navegación por teclado en `Ctrl+K`, búsqueda sobre los 3.000 registros de historial y compilación Release con `lto = true`, `codegen-units = 1` y `strip = true`.

## [0.8.0] — 2026-11-30

### Perfiles independientes, Auto-Sync E2EE y Analítica de Privacidad
- **Perfiles independientes (`Personal`, `Trabajo`, `Gaming` o personalizados):** cada perfil cuenta con su propio directorio aislado (`bookmarks.json`, `history.json`, `notes.json`, `settings.json`, `userscripts.json`, bóveda cifrada `vault.enc` y perfil WebView2 de cookies/sesiones independiente), compartiendo únicamente el caché compilado de filtros comunitarios. Soporta ventanas en paralelo por perfil (`--profile=<id>`), indicador de perfil activo en la barra y creación de accesos directos individuales en el Escritorio (`Ferrum — Trabajo.lnk`).
- **Sincronización E2EE automática en segundo plano (GitHub Gist privado):** nuevo interruptor **Auto-Sync** con token y clave E2EE protegidos localmente vía **Windows DPAPI**; realiza **auto-pull silencioso al abrir** (comprobando `updated_at` del Gist remoto para evitar descargas innecesarias y preservando las claves DPAPI locales de cada PC) y **auto-push inteligente con debounce** tras editar marcadores, notas, bóveda, userscripts o ajustes.
- **Resumen y gráfica histórica de privacidad en Escudo:** panel visual estilo Apple Obsidian con **gráfica minimalista de 7 días**, **tiempo estimado y ancho de banda ahorrados**, distribución por categoría (Anuncios, Rastreadores, Analítica, Social, Malware/Minero, Popups) y **Top 5 dominios rastreadores bloqueados**, persistido localmente entre sesiones con opción de reinicio.

## [0.7.2] — 2026-11-30

### Corrección en Modo Twitch Discreto
- **Eliminado el parpadeo negro y cortes de audio en directos de Twitch:** se reemplazaron los selectores amplios (como `ax-overlay`) por detección estricta exclusiva de los marcadores oficiales de anuncio de video (`video-ad-label` y `video-ad-countdown`) con texto visible, confirmación de 2 ciclos al entrar y 3 al salir.
- **Aislamiento total respecto a React:** el mini-video usa un atributo `data-ferrum-tw-ad="1"` directo sobre `<video>` y la tarjeta flotante Apple Obsidian se monta en un Shadow DOM cerrado fuera del reproductor de Twitch, evitando cualquier colisión con re-renders de React.

## [0.7.1] — 2026-11-30

### Modo Twitch Discreto y endurecimiento de Seguridad
- **Modo Twitch Discreto (`twitch.tv`):** detecta automáticamente los cortes de anuncios SSAI en el reproductor de Twitch, **silencia el anuncio automáticamente** (restaurando tu volumen y estado de silencio exactos al volver el stream), **reduce el video del anuncio a una mini-pantalla atenuada en la esquina inferior derecha** con una tarjeta Apple Obsidian limpia y contador en vivo (manteniendo el chat y controles accesibles + botones *Activar sonido* / *Ver normal*), y oculta banners promocionales independientes. Cero impacto de CPU/RAM fuera de `*.twitch.tv`.
- **Bloqueador nativo de ventanas emergentes (Popups):** intercepta `NewWindowRequested` en WebView2 verificando `IsUserInitiated` + el motor `adblock-rust`, bloqueando popups no solicitados y publicitarios mientras permite enlaces e inicios de sesión iniciados por el usuario.
- **Endurecimiento nativo de WebView2 (sin telemetría externa):** activa la Prevención de Rastreo local de WebView2 (`Balanced`), desactiva el guardado automático de contraseñas de Edge (`SetIsPasswordAutosaveEnabled(false)`) para que todas tus credenciales queden exclusivamente en la Bóveda cifrada Argon2id de Ferrum, y oculta la barra de estado redundante de Edge.
- **Protección Anti-Phishing IDN (Punycode) y bloqueo de esquemas peligrosos:** detecta dominios internacionalizados `xn--` (ataques homógrafos) mostrando una alerta ámbar en el omnibox, popover del sitio y panel Escudo; bloquea navegaciones directas `javascript:`, `vbscript:` y `data:text/html`.
- **Feed URLhaus Malware + Anti-Fingerprinting reforzado:** añade la lista comunitaria **URLhaus Malware** al motor local `adblock-rust`, amplía la lista interna anti-malware/mineros, normaliza `hardwareConcurrency`/`deviceMemory` y limpia atributos `a[ping]` de rastreo al hacer clic.
- **Panel Escudo y Seguridad rediseñado:** nueva tarjeta superior de **Postura de seguridad** con puntuación en tiempo real, indicador TLS/HTTP/Punycode corregido y acceso rápido al Modo Twitch Discreto desde el candado de la barra al visitar Twitch.

## [0.7.0] — 2026-11-30

### Productividad, personalización y privacidad granular
- **Marcadores con carpetas, edición inline, reordenado drag & drop y exportación HTML:** organiza marcadores en carpetas con filtros rápidos, edita título/URL/carpeta sin borrar, reordena arrastrando y exporta en formato estándar Netscape HTML.
- **Importador ampliado con estructura de carpetas:** detecta e importa marcadores (conservando carpetas) desde **Chrome, Edge, Brave, Vivaldi, Opera y Opera GX**.
- **Temas de acento y estilos de Nueva Pestaña (Apple Obsidian):** elige entre 6 acentos sutiles (*Plata, Zafiro, Esmeralda, Amatista, Ámbar, Rosa*) y 4 fondos de Nueva Pestaña (*Obsidian, Aurora, Cuadrícula, Reloj minimalista*).
- **Inspector de cookies por sitio:** consulta las cookies activas del sitio actual (nombre, dominio y atributos `HttpOnly`/`Secure`/`Sesión`, sin exponer valores) y elimina cookies individuales en 1 clic desde el panel Escudo.
- **Modo Lectura mejorado (`Alt+R`):** añade lectura en voz alta (**Escuchar / Detener** vía Web Speech API), contador de palabras + tiempo estimado y barra superior de progreso de lectura.
- **Mantenimiento automático:** actualización silenciosa semanal de listas comunitarias EasyList/EasyPrivacy/Fanboy y actualización de dependencias Rust (`wry 0.57.4`, `psl 2.1.268`, etc.).

## [0.6.1] — 2026-11-27

### Optimización de memoria RAM sin perder fluidez
- **Origen compartido `ferrum://localhost/*` + `--process-per-site`:** todas las vistas de interfaz (`chrome`, `panel`, `overlay`, `newtab` y `spare_tab`) ahora comparten **1 solo proceso renderer (~37 MB)** en lugar de 7 renderers separados (~375 MB), reduciendo el Working Set en reposo en casi **50 %** (`731 MB → 371 MB`) manteniendo apertura instantánea (`0 ms`).
- **Creación bajo demanda (lazy) de WebViews opcionales:** la barra vertical (modo Arc) y el divisor de Vista Dividida solo se crean cuando se activan y se destruyen al cerrarse.
- **Suspensión suave (`ICoreWebView2_3::TrySuspend()` / `Resume()`):** las pestañas ocultas inactivas por ≥ 60 s (sin audio ni carga activa) liberan memoria V8/compositor automáticamente y despiertan en ~1–3 ms sin recargar la página.
- **Flags livianos de WebView2** (desactiva servicios de fondo y funciones extra de Edge sin tocar aceleración GPU) y **medición real de RAM privada (`PrivateWorkingSetSize`)** en el Monitor de pestañas (`Shift+Esc`).

## [0.6.0] — 2026-11-24

### Distribución y calidad nativa en Windows
- **Ícono HD multi-resolución (`16` a `256 px`):** generación supersampled en `build.rs` con PNG `256×256` incrustado en `.ico` y `64×64` RGBA para barra de tareas y Alt+Tab nítidos en pantallas HiDPI.
- **Integración 100 % nativa Win32 (cero `powershell.exe`):** registro de navegador predeterminado vía `RegCreateKeyExW`/`RegSetValueExW` y creación de accesos directos vía COM `IShellLinkW` + `IPersistFile`, evitando falsos positivos de antivirus.
- **Instalador Windows automático (Inno Setup 6):** `ferrum-browser-setup-x64.exe` (sin permisos de administrador, con desinstalador limpio, detección de WebView2 Runtime y firma en `SHA256SUMS.txt`).
- **Asistente de bienvenida (primer arranque):** guía opcional de 3 pasos en Nueva Pestaña para elegir diseño, importar marcadores en 1 clic y registrar en Windows.

### Productividad y navegación diaria
- **Grupos de pestañas colapsables con color:** agrupa, colapsa, cambia de color, arrastra pestañas a grupos y desagrupa en modo Minimalista, Compacto y Vertical; persistidos entre sesiones.
- **Omnibox inteligente:** calculadora local instantánea (`=2+2*5`, `15% de 240`), conversor de unidades (`100 km a mi`, `32 c a f`, `2 gb to mb`), filtros (`@tabs`, `@bm`, `@hist`), bangs integrados (`!yt`, `!gh`, `!w`, `!mdn`, `!rs`, `!npm`, `!tr`, `!r`, `!maps`, `!amz`) y atajos de búsqueda personalizados desde Ajustes.
- **Popover rápido de Escudo y Permisos:** clic en el candado de la barra para pausar escudo, ajustar zoom/lectura/OLED, gestionar permisos del sitio y borrar cookies en 1 clic sin abrir el panel lateral.
- **Monitor de pestañas y RAM (`Shift+Esc`):** telemetría real de procesos Windows (`GetProcessMemoryInfo` sobre el árbol Ferrum + WebView2) y botón *"Hibernar todas las inactivas"*.
- **Gesto de arrastrar pestaña hacia abajo** o `Ctrl+Shift+M` para abrirla en ventana independiente, **cambio rápido de Espacio (`Ctrl+Alt+1..9`)** y **Traducir selección al español** desde el menú contextual.

### Sincronización y estabilidad
- **Sincronización E2EE Zero-Knowledge vía GitHub Gist privado:** cifra marcadores, ajustes, notas, userscripts y bóveda localmente con Argon2id + AES-256-GCM antes de subir; el token personal de GitHub se protege en disco con **Windows DPAPI (`CryptProtectData`)**.
- **Reportes locales de fallos + recuperación segura:** si una sesión se cierra de forma inesperada, Ferrum restaura las pestañas en modo hibernado para evitar bucles de error y guarda diagnósticos sin URLs ni secretos en `crashes/`.
- **Arquitectura modular:** refactorización de `src/browser.rs` en 6 submódulos especializados (`mod`, `tabs`, `layout`, `ipc`, `ui_sync`, `features`).

## [0.5.0] — 2026-11-24
- Actualizador automático verificado obligatoriamente con `SHA-256` contra GitHub Releases y reemplazo atómico en Windows.
- Workflows de CI y Release automático en GitHub Actions (`windows-latest`).
- Borrado seguro de secretos en memoria (`zeroize`), limpieza automática del portapapeles (30 s), `ShellExecuteW` nativo y confirmación en dos pasos para descargas ejecutables.
- Reestructuración responsive de Ajustes, barras y redimensionado exacto en píxeles físicos; eliminación del bloqueo al abrir 10+ pestañas (`ControlFlow::Wait` + modo `--stress-test`).
