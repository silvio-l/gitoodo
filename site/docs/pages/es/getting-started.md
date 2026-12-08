# Primeros pasos

Gitoodo es un orquestador para tus repositorios: describes lo que quieres construir, Gitoodo lo convierte en issues y deja que agentes de programación (Claude Code, Codex o Gemini CLI) trabajen en ellos como **workers** hasta que los pull requests estén fusionados. Cada repositorio es un puesto de trabajo: la barra lateral lista debajo sus sesiones en curso, su vista las muestra como mosaicos y un interruptor activa el piloto automático o lo pausa. Sin el orquestador solo queda **Para mí**: Gitoodo reúne entonces lo que te espera. Esta página te lleva de la instalación al primer worker.

## Qué necesitas

- Un Mac con Apple Silicon, o Windows 10/11 (x64).
- Una cuenta en Forgejo, Gitea, GitHub o GitLab; también funcionan las instancias autoalojadas.
- Para el orquestador: una CLI de agente que ya uses y con la sesión iniciada (Claude Code, Codex o Gemini CLI). Los workers se ejecutan con tu propia suscripción; Gitoodo no necesita clave de API.

## Instalar {#install}

**macOS (Apple Silicon).** Una línea en Terminal descarga la versión firmada y notarizada, comprueba su SHA-256, instala Gitoodo en `/Applications` (o `~/Applications`), enlaza el comando `gitoodo` en `~/.local/bin` y abre la app. Si la ejecutas de nuevo, actualiza en el sitio; no necesita sudo.

```sh
curl -fsSL https://gitoodo.com/install.sh | bash
```

Para eliminar Gitoodo por completo (app, comando, servicios, ajustes, cachés, registros, tokens guardados, la habilidad del agente y los permisos de privacidad):

```sh
curl -fsSL https://gitoodo.com/uninstall.sh | bash
```

Pregunta antes de borrar repositorios que Gitoodo ha clonado y nunca toca tus propias copias de trabajo; `--dry-run` solo muestra lo que eliminaría.

**Windows 10/11 (x64).** Una línea en PowerShell lee la versión, comprueba el SHA-256 del instalador y su editor (la firma de código), instala Gitoodo solo para tu usuario en `%LOCALAPPDATA%\Gitoodo`, añade el comando `gitoodo` a tu PATH y abre la app. Si la ejecutas de nuevo, actualiza en el sitio; no necesita derechos de administrador.

```powershell
irm https://gitoodo.com/install.ps1 | iex
```

Mientras el instalador de Windows de una versión aún no esté firmado, el comando se detiene antes de instalar nada y lo indica; en ese caso descarga el `.exe` de instalación desde la sección de descargas. Windows SmartScreen avisará entonces de un editor desconocido: elige **Más información** y luego **Ejecutar de todas formas**.

Para eliminar Gitoodo por completo (app, comando, tarea en segundo plano, ajustes, cachés, registros, tokens guardados en el Administrador de credenciales, inicio automático y la habilidad del agente):

```powershell
irm https://gitoodo.com/uninstall.ps1 | iex
```

Igual que en macOS, pregunta antes de borrar repositorios que Gitoodo ha clonado y nunca toca tus propias copias de trabajo. Las opciones van después del script, por ejemplo `& ([scriptblock]::Create((irm https://gitoodo.com/uninstall.ps1))) -DryRun`. También puedes descargar el `.exe` de instalación desde la página de versiones del proyecto y ejecutarlo; comprueba el editor antes de aprobar un aviso del sistema. Si quitas Gitoodo en Configuración de Windows → Aplicaciones, solo se va la app: con el paquete MSIX se quedan el servicio en segundo plano que configuraste, los ajustes y los tokens guardados; la línea de arriba también los quita.

**Desde el código fuente.** Con Rust, Node.js y los requisitos previos de Tauri 2 instalados, `npm ci` y `npm run tauri build` crean los instaladores para el sistema actual; consulta [Compilación](dev:building).

## La introducción

Al arrancar por primera vez, Gitoodo te guía por una breve introducción. Puedes saltarte cualquier paso y repetir toda la introducción más tarde en **Ayuda y comentarios → Primeros pasos**.

1. **Idioma.** Gitoodo sigue el idioma del sistema; Ajustes → General lo cambia.
2. **¿Cómo debe funcionar Gitoodo?** Elige **Orquestador** (recomendado) o **Directo**. Puedes cambiar en cualquier momento en Ajustes → Modo.
3. **Conecta tu forja.** Introduce la dirección del servidor y un token. El asistente de tokens pregunta qué debe hacer Gitoodo con tus repositorios (preseleccionado según el modo que acabas de elegir), abre la página de tokens de tu forja y lista en un solo bloque todos los permisos que el token necesita para ello, con su motivo y el rol que necesita tu cuenta. Confirma que has configurado esos permisos, pega el token y haz clic en **Comprobar**. El token va al almacén de secretos del sistema (Llavero de macOS, Administrador de credenciales de Windows), nunca a un archivo ni a un registro.
4. **Repos.** Activa los repositorios que Gitoodo debe leer. Los repositorios desactivados no se consultan en absoluto.
5. **Configura el orquestador** (solo en modo orquestador). Gitoodo configura todos los repositorios que acabas de elegir de la misma manera: etiquetas, activación y una copia local, además del servicio en segundo plano, la habilidad y el dispatcher.
6. **Notificaciones.** Permite las notificaciones para que Gitoodo pueda avisarte cuando espera una decisión, incluso con la ventana cerrada. Un clic en una notificación abre aquello de lo que trata: la pregunta, el issue en su repositorio, los equipos de workers o la página de estado.
7. **Inicio y atajo.** Decide si Gitoodo arranca al iniciar sesión y qué atajo de teclado lo abre desde cualquier app.
8. **Estadísticas de uso.** El último paso muestra las estadísticas de uso anónimas con lo que envían; puedes desactivarlas ahí. No se envía nada antes de terminar la introducción.

Después, Gitoodo vive en la barra de menús de macOS o en el área de notificaciones de Windows como una marca de verificación. Cuando la marca se pone roja, algo te espera.

## Primero, el modo orquestador

Si elegiste el orquestador, la introducción termina con el **asistente de configuración**. Comprueba cada parte de la configuración en el acto y hace lo que falta:

- el servicio en segundo plano (`gitoodo service install`: launchd, una unidad de usuario de systemd o una tarea programada),
- las etiquetas de estado en cada repositorio,
- activar el repositorio para la orquestación y una copia de trabajo local,
- las instrucciones para agentes y la habilidad opcional `gitoodo-questions`,
- el dispatcher, que arranca los workers, y una comprobación de que tu CLI de agente está instalada y con la sesión iniciada.

Puedes abrir el asistente de nuevo en Ajustes → Modo con **Iniciar configuración**; cada paso también funciona a mano, consulta [Configuración del orquestador](dev:orchestrator-setup).

A partir de ahí, el trabajo va así:

1. Lleva issues al repositorio, de cualquiera de las dos formas: describe tu plan en la pestaña **Chat** y el orquestador sugiere repositorios e issues y los crea solo después de tu clic; o escribe los issues tú mismo, en la forja o con **Nueva tarea** en la vista de un repositorio. Gitoodo trata ambos casos por igual.
2. El dispatcher arranca un worker por cada issue listo, cada uno en su propio worktree y rama. Cada uno se ejecuta como una sesión: bajo su repositorio en la barra lateral y como un mosaico en la vista de ese repositorio. Un clic amplía el mosaico; ahí tomas el control, envías una instrucción al agente, pausas, continúas, cancelas o reinicias. El encabezado indica en cada vista si todo funciona o cuántas cosas te necesitan.
3. Cuando un worker necesita una decisión, pregunta en su issue. La pregunta aparece en **Para mí** como una tarjeta de respuesta con la recomendación ya marcada.
4. Los pull requests terminados se fusionan con el estilo que permite tu repositorio; consulta [Fusión y versión](doc:merge-and-release).

La versión de la Mac App Store no tiene orquestador: su sandbox no permite servicios en segundo plano ni workers. El orquestador viene con la descarga directa.

## Solo «Para mí» (modo directo)

El modo directo no necesita nada más que una cuenta. Gitoodo consulta tus forjas desde la app y muestra lo que te espera en todos los repositorios y cuentas: preguntas en issues, issues asignados, solicitudes de revisión y etiquetas de estado, con el contador de la bandeja y notificaciones. No arranca workers y no toca las etiquetas. Ambos modos leen los mismos issues, así que puedes empezar en modo directo y cambiar al orquestador más tarde en Ajustes → Modo.

## Siguientes pasos

- [Uso diario](doc:daily-use): las cuatro pestañas y cómo es un día con Gitoodo.
- [Preguntas](doc:questions): cómo preguntan los agentes y cómo respondes tú.
- [Ajustes](doc:settings): todos los ajustes en un solo lugar.
- [Solución de problemas](doc:troubleshooting) y las [preguntas frecuentes](doc:faq) si algo no funciona.
