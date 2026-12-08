<!-- description: Agentes de programación toman tus issues de GitHub listos, abren un pull request por cada uno y lo fusionan tras las comprobaciones. En GitLab, con MR. -->

# Deja que agentes de programación resuelvan tus issues de GitHub

Con Gitoodo, un issue de GitHub listo se convierte en un pull request fusionado sin que tengas que iniciar una sesión: un worker toma el issue, abre un pull request y el dispatcher lo fusiona en cuanto pasan las comprobaciones que exige tu repositorio. Esta página muestra cada paso del camino y lo que configuras una sola vez. GitLab funciona igual con merge requests.

## Qué necesitas

- Una cuenta de GitHub y un token. El asistente de tokens abre la página de tokens clásicos de GitHub con los permisos preseleccionados y explica cada uno; también funciona un token de grano fino, con los permisos elegidos a mano. La lista está en [Tokens de la forja](dev:forge-tokens) (inglés).
- Una CLI de agente que ya uses y con la sesión iniciada: Claude Code, Codex o Gemini CLI. Los workers se ejecutan con tu suscripción; Gitoodo no necesita clave de API.
- Gitoodo en modo orquestador; [Primeros pasos](doc:getting-started) te guía por la configuración.

## Del issue a la fusión

1. **El issue queda listo.** Un issue de alguien de confianza (tú, personas con acceso de escritura, miembros de la organización propietaria, tus autores de confianza) está listo en cuanto su descripción está completa, o en cuanto lleva la etiqueta `ready`. Los issues de cualquier otra persona reciben primero una pregunta de aprobación y nunca arrancan un worker por sí solos.
2. **Arranca un worker.** Por cada issue listo, el dispatcher arranca un worker en su propio worktree y rama, como `gitoodo/42-login-fix`. Lo ves como una sesión bajo el repositorio en la barra lateral y puedes tomar el control en cualquier momento.
3. **El agente pregunta si falta una decisión.** Escribe la pregunta en el issue; Gitoodo la muestra en **Para mí** como una tarjeta de respuesta con la recomendación ya marcada. Tu respuesta vuelve como un comentario breve y el worker continúa. Consulta [Preguntas](doc:questions).
4. **Se abre un pull request.** El worker sube su rama y abre un pull request con `Closes #42`. No tiene token propio: Gitoodo sube por él con la cuenta conectada. El issue pasa a `in-review`.
5. **Las comprobaciones deciden.** Gitoodo lee las comprobaciones obligatorias de la protección de rama y de los rulesets de la rama base. Si una comprobación falla, el pull request vuelve a su worker con el fallo; si la rama está desactualizada, Gitoodo la actualiza.
6. **La fusión.** Gitoodo fusiona con el estilo que permite tu repositorio (squash por defecto), exactamente el commit que se comprobó, cierra el issue y elimina el worktree.

## Configurar una sola vez

- **Comprobaciones obligatorias.** Sin ninguna comprobación, Gitoodo espera tres minutos a que aparezca una y luego fusiona. Añade un workflow de CI y hazlo obligatorio en tu protección de rama o ruleset. [Fusión automática segura](doc:safe-auto-merge) lista todo lo que debe cumplirse antes de una fusión.
- **Cuenta de fusión.** Si tu regla restringe quién puede subir cambios, la cuenta de fusión debe estar en esa lista. **Permitir la cuenta de fusión** añade un usuario; un equipo lo cambias en GitHub. Detalles en [Reglas de rama](dev:branch-rules) (inglés).
- **Estilo de fusión.** Fija el predeterminado en Ajustes → Dispatcher y el estilo propio de un repositorio en sus ajustes, en **Fusión**; consulta [Fusión y versión](doc:merge-and-release).

## GitLab: issues y merge requests

En GitLab, los workers abren merge requests. Con «Pipelines must succeed» decide la pipeline del último commit; en proyectos con fusiones fast-forward o semilineales, GitLab hace el rebase de la rama por sí mismo. La cuenta de fusión necesita **Allowed to merge** en la rama base protegida. Gitoodo aún no lee las reglas de rama de GitLab: si se rechaza una fusión, una tarjeta enlaza al ajuste.

## Empezar

[Descarga Gitoodo](site:es/#download) y sigue [Primeros pasos](doc:getting-started) desde la instalación hasta el primer pull request fusionado.
