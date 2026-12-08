# Preguntas frecuentes

Respuestas breves a las preguntas más habituales. Si tienes un problema en la app, empieza por [Solución de problemas](doc:troubleshooting).

## ¿Qué forjas admite Gitoodo?

Forgejo, Gitea, GitHub y GitLab, también instancias autoalojadas, en ambos modos. Puedes conectar varias cuentas de distintas forjas a la vez.

## ¿Necesito una clave de API para los agentes?

No. Los workers y el chat del orquestador ejecutan las CLI de agentes que ya usas (Claude Code, Codex o Gemini CLI) con tu propia suscripción. Gitoodo comprueba que la CLI esté instalada y con la sesión iniciada; nunca te pide una clave de API.

## ¿Qué diferencia hay entre el modo orquestador y el modo directo?

Como **orquestador**, Gitoodo divide los planes en issues, arranca un agente de programación para cada issue listo y fusiona el resultado; los servicios en segundo plano mantienen las etiquetas y la cola de trabajo. Cada repositorio con el piloto automático activado trabaja sus issues por sí solo; ves las sesiones en su vista e intervienes cuando hace falta. En el **modo directo** solo queda **Para mí**: lo que te espera (preguntas, issues, pull requests, etiquetas de estado), y el trabajo lo empiezas tú. Ambos leen los mismos issues; en Ajustes → Modo puedes cambiar en cualquier momento. Consulta [Primeros pasos](doc:getting-started).

## ¿Por qué la versión de la Mac App Store no tiene orquestador?

El sandbox de la tienda no permite servicios en segundo plano ni workers. El orquestador viene con la descarga directa; la versión de la tienda ofrece el modo directo con **Para mí**.

## ¿Dónde se guardan mis tokens?

Solo en el almacén de secretos del sistema: el Llavero de macOS, el Administrador de credenciales de Windows o Secret Service. Los servicios sin interfaz los leen de las credenciales de systemd o del entorno del servicio. Los tokens nunca se escriben en archivos de ajustes, registros, mensajes de error ni en la interfaz de la app. Qué permisos necesita un token y por qué figura en [Tokens de la forja](dev:forge-tokens).

## ¿A qué servidores se conecta Gitoodo?

A los servidores de forja que has configurado, al webhook de las notificaciones de chat opcionales, al relé de comentarios solo cuando pulsas Enviar y a las estadísticas de uso anónimas, salvo que las desactives. La lista completa con lo que se envía es el [inventario de red](dev:network-inventory).

## ¿Puedo desactivar las estadísticas de uso?

Sí. El último paso de la introducción muestra el interruptor con lo que se envía, y Ajustes → General lo tiene en cualquier momento. No se envía nada antes de terminar la introducción, y las estadísticas nunca contienen nombres de repositorios o cuentas, contenidos, tokens ni direcciones de servidores.

## ¿Tengo que escribir yo todos los issues?

No, hay dos formas. Puedes escribir los issues tú mismo, en la forja o con **Nueva tarea** en la vista de un repositorio. O dejar que se creen: describe tu objetivo en la pestaña **Chat** y el orquestador redacta los issues, cada uno como una tarjeta con título, texto y etiquetas; un issue solo se crea cuando haces clic en **Aplicar**. Gitoodo trata ambos casos por igual: el chat escribe con tu cuenta conectada, así que de cualquier modo el issue es tuyo, queda listo por sí solo cuando su descripción está completa y un worker lo recoge. Consulta [Chat](doc:chat). Un worker también puede proponer un issue de seguimiento cuando encuentra trabajo fuera de su propio issue. Gitoodo lo abre con un enlace al issue original y entra en la cola como tus propios issues. Si quieres leer cada propuesta antes, activa **Aprobar cada seguimiento antes de trabajar en él** en los ajustes del repositorio, en Workers; entonces espera tu sí en **Para mí**.

## ¿Cómo me preguntan algo los agentes?

Un worker que necesita una decisión escribe un bloque de pregunta en su issue, en el [formato de preguntas](dev:question-format) abierto. Gitoodo lo muestra en **Para mí** como una tarjeta de respuesta con las recomendaciones ya marcadas; al enviar se publica un comentario breve como `1b 2 sí`. Siempre puedes responder con un comentario normal en la forja. Al principio la lista solo muestra lo que espera en repositorios con el piloto automático activado, agrupado por repositorio y con las preguntas antes que las tareas; el resto queda tras el aviso «N más de repos sin piloto automático – mostrar» al final y no cuenta en ningún sitio. Para verlo y contarlo todo, activa «Preguntas también de repos sin piloto automático» en Ajustes → Notificaciones. Consulta [Preguntas](doc:questions).

## ¿Necesito la habilidad `gitoodo-questions`?

No, es opcional. Enseña a los agentes de programación a preguntar exactamente en el formato de Gitoodo. Sin ella, las preguntas escritas a mano se muestran como texto sin formato con un campo de comentario libre. Para Claude Code, instálala en Ajustes → Habilidad; para Codex y otros agentes, copia la sección de `skill/agents-section.md` en el `AGENTS.md` de tu repositorio.

## ¿Cómo fusiona Gitoodo los pull requests?

El dispatcher fusiona un pull request terminado en cuanto pasan sus comprobaciones, con el estilo de fusión que elijas en Ajustes → Dispatcher (squash por defecto), de forma global o por repositorio. Si el repositorio no permite ese estilo, usa el primero permitido entre squash, solo fast-forward, commit de fusión y rebase. Las etiquetas de retención y de veto detienen pull requests concretos; consulta [Fusión y versión](doc:merge-and-release) y la [referencia del dispatcher](dev:dispatcher).

## ¿Pueden los workers ejecutarse en otros equipos?

Sí. Otros hosts ejecutan workers por SSH: `gitoodo host add <name> <ssh-target>` registra un host, que necesita `gitoodo` en su `PATH`. Consulta [Satélites](dev:satellites).

## ¿Cómo actualizo o elimino Gitoodo?

En macOS, Gitoodo se actualiza solo: cuando hay una versión nueva, la app la descarga, comprueba su SHA-256, la firma Developer ID y la notarización como la línea de instalación, y se reinicia en cuanto se cierra la ventana. Un aviso lo explica en el primer inicio; puedes desactivarlo en cualquier momento en Ajustes → Acerca de Gitoodo («Actualizar automáticamente»), donde también está «Actualizar ahora». Un paquete cuya suma de verificación o firma no coincide se descarta y no cambia nada. Ejecutar de nuevo la línea de instalación sigue actualizando en el sitio. La línea de desinstalación elimina la app, el comando, los servicios, los ajustes, las cachés, los registros, los tokens guardados y la habilidad; consulta [Primeros pasos](doc:getting-started#install).

## ¿Dónde informo de un error o pido una función?

Usa **Enviar comentarios** en el menú Ayuda o en Ajustes → Acerca de Gitoodo; solo se envía cuando pulsas Enviar. Los cambios de código van como pull request contra `dev`.
