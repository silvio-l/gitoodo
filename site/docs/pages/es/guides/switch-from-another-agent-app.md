<!-- description: ¿Vienes de otra app de agentes de programación? Qué cambia cuando tus issues son la cola, qué sigue igual y tus primeros pasos con Gitoodo. -->

# Cambiar desde otra app de agentes de programación

Si ya ejecutas agentes de programación en paralelo con otra app, Gitoodo cambia sobre todo una cosa: ya no inicias cada sesión tú mismo. Tus issues son la cola y Gitoodo arranca un worker en cuanto uno está listo. Esta página muestra qué cambia, qué sigue igual y cómo probarlo con un solo repositorio.

## Qué cambia

- **Issues en lugar de sesiones que inicias tú.** Escribes issues en tu forja o en Gitoodo, o describes un plan en el chat y dejas que Gitoodo redacte los issues. Cada issue listo recibe su propio worker, worktree y rama.
- **Las preguntas llegan a ti.** Un worker que necesita una decisión pregunta en su issue. Respondes en una tarjeta en **Para mí**, en lugar de vigilar terminales a la espera de una solicitud.
- **El pull request es el resultado.** Cada worker termina con un pull request, y Gitoodo lo fusiona tras las comprobaciones que exige tu repositorio, con el estilo que tu repositorio permite.
- **El estado vive en la forja.** Las etiquetas, los comentarios y los pull requests registran lo que ha pasado. Gitoodo reconstruye su vista a partir de ellos; si dejas de usarlo, el trabajo y su historial siguen en la forja.

## Qué sigue igual

- **Tu CLI de agente y su inicio de sesión.** Los workers ejecutan Claude Code, Codex o Gemini CLI tal como están instalados en tu ordenador, con la sesión iniciada con tu cuenta y con tu suscripción. Gitoodo no necesita clave de API. Los ajustes de permisos y de sandbox de los workers se aplican por sesión y no se escriben en la configuración propia del agente.
- **Tus copias de trabajo.** En una copia tuya, Gitoodo solo descarga cambios y añade sus propias ramas `gitoodo/…` y worktrees en una carpeta propia. Nunca cambia de rama, restablece ni limpia tu árbol de trabajo, y nunca toca tus ramas, tus stashes ni los worktrees que crearon otras herramientas.
- **Tu forja y tus reglas.** La protección de rama, las comprobaciones obligatorias y las revisiones siguen mandando; Gitoodo las espera.
- **Puedes seguir interviniendo.** Cada worker es una sesión que puedes abrir, controlar tú mismo, enviarle una instrucción, pausar o cancelar.

## Primeros pasos

1. [Descarga Gitoodo](site:es/#download), instálalo y elige **Orquestador** en la introducción.
2. Conecta tu forja y activa un solo repositorio. Para los issues abiertos, elige tratar solo los nuevos, así nada antiguo arranca por sí solo.
3. Deja que la configuración compruebe tus reglas de rama e instale los servicios en segundo plano. Asegúrate de que el repositorio tiene un job de CI; consulta [Fusión automática segura](doc:safe-auto-merge).
4. Crea una pequeña tarea de prueba con **Nueva tarea** en la vista del repositorio, o ponle a un issue existente la etiqueta `ready`.
5. Sigue al worker como sesión bajo el repositorio, responde a sus preguntas en **Para mí** y echa un vistazo al pull request que abre.

Cuando eso funcione, activa más repositorios y sube el número de workers; consulta [Ejecutar varios agentes de programación en paralelo](doc:parallel-coding-agents).

## Empezar

[Primeros pasos](doc:getting-started) cubre en detalle la instalación y la introducción.
