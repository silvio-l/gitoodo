<!-- description: Cuándo fusiona Gitoodo por sí solo el pull request de un agente: comprobaciones, revisiones, retener y vetar, autores de confianza y permisos. -->

# Fusión automática segura para pull requests de agentes de programación

Gitoodo fusiona por sí solo el pull request de un worker, pero solo cuando las reglas de tu repositorio lo permiten. Esta página lista lo que debe cumplirse antes de una fusión, lo que puedes detener en cualquier momento y qué texto puede guiar a un worker. Cada punto enlaza a la referencia detallada.

## Qué debe cumplirse antes de una fusión

- **Las comprobaciones obligatorias han pasado.** Gitoodo las lee de tu forja: la protección de rama y los rulesets en GitHub, la regla de protección de la rama base en Forgejo y Gitea, «Pipelines must succeed» en GitLab. Si la forja no exige nada, debe pasar cada comprobación notificada en el pull request. Puedes añadir comprobaciones propias por repositorio en sus ajustes, en el apartado de fusión.
- **Se fusiona exactamente el commit comprobado.** Cada fusión está fijada al commit cuyas comprobaciones pasaron. Un push más reciente tiene que volver a pasar las comprobaciones.
- **Las revisiones obligatorias están hechas.** Si tu regla exige aprobaciones, el pull request espera a una persona y una tarjeta muestra cuántas faltan todavía. Gitoodo nunca aprueba su propio trabajo.
- **La regla permite fusionar a la cuenta de fusión.** Si no, la forja rechaza la fusión, Gitoodo no lo vuelve a intentar hasta que cambie la regla y muestra en **Para mí** una tarjeta con la causa y la solución, como **Permitir la cuenta de fusión**. Consulta [Reglas de rama](dev:branch-rules) (inglés).

Una comprobación fallida devuelve el pull request a su worker con el fallo. Un conflicto de fusión real nunca se fuerza: el pull request recibe un comentario con los archivos afectados y el issue te espera.

## Sin CI: configúrala primero

Si un pull request no tiene ninguna comprobación, Gitoodo espera tres minutos a que aparezca una y luego fusiona. Así los repositorios sin CI siguen funcionando, pero nada prueba el código. Por eso, dale a cada repositorio con el piloto automático activado un job de CI y hazlo obligatorio en la regla de rama. **Configurar proyecto** en los ajustes puede añadir un workflow inicial de control que completas con tus comprobaciones reales.

## Lo que puedes detener en cualquier momento

- **Retener** un solo pull request: espera hasta que lo liberes. **Vetar**: nunca se fusiona automáticamente y el issue te espera. Ambos en [Fusión y versión](doc:merge-and-release#control).
- **Pausar** un repositorio con el interruptor de su fila en la barra lateral o en su vista: allí no arranca ningún worker nuevo.
- **Detener todo** en la barra de título, el menú de la bandeja o con Cmd/Ctrl+Shift+H lo detiene todo a la vez: no se ejecuta ningún worker, no se fusiona nada y no se escribe nada en la forja. **Reanudar** devuelve cada repositorio a como estaba.

Un límite: la fusión automática que ya está activada en la forja solo se puede detener allí.

## Qué texto llega a un worker

- Solo los issues de personas de confianza quedan listos por sí solos: tú, tu cuenta de worker, las personas con acceso de escritura, los miembros de la organización propietaria del repositorio y los usuarios de **Autores de confianza**. Los issues de cualquier otra persona esperan tu aprobación.
- Los comentarios de personas que no son de confianza nunca guían a un worker y nunca cuentan como respuesta.
- Los pull requests de autores que no son de confianza nunca se fusionan automáticamente.

## Workers con comprobación de permisos

Por defecto, los workers se ejecutan sin solicitudes de permiso, porque no hay nadie para responderlas, y solo les llega texto de confianza. Para repositorios donde hay más en juego, normalmente los públicos, activa **Workers con comprobación de permisos** en los ajustes del repositorio: entonces se aplican como segunda línea el modo de permisos y el sandbox del propio agente. Detalles en el [modelo de seguridad](dev:security) (inglés).

## Ver qué ha pasado

El registro de actividad de la [página de estado](doc:status#activity) lista cada escritura en la forja, fusiones incluidas, con hora, repositorio, elemento y motivo.

## Empezar

[Descarga Gitoodo](site:es/#download) y sigue [Primeros pasos](doc:getting-started); la configuración comprueba tus reglas de rama cuando activas el piloto automático.
