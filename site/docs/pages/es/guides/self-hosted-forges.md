<!-- description: Deja que agentes de programación resuelvan los issues de tu propio servidor Forgejo o Gitea: cuenta, token, etiquetas, piloto automático y reglas de rama. -->

# Agentes de programación en tu Forgejo o Gitea autoalojado

Gitoodo convierte los issues de tu propio servidor Forgejo o Gitea en trabajo para agentes de programación: un worker por cada issue listo y, al final, un pull request fusionado con el estilo que permite tu repositorio. Esta guía te lleva desde la dirección del servidor hasta el primer pull request fusionado y muestra qué reglas de rama necesita el piloto automático.

## Por qué encaja con una forja autoalojada

- Forgejo y Gitea son compatibles igual que GitHub y GitLab, en cualquier dirección y junto a cuentas en otras forjas.
- No hay ningún servidor de Gitoodo de por medio: la app y sus servicios en segundo plano hablan directamente con tu forja desde tu ordenador. Qué direcciones contacta Gitoodo y por qué figura en el [inventario de red](dev:network-inventory) (inglés).
- Los workers ejecutan la CLI de agente que ya usas y con la sesión iniciada (Claude Code, Codex o Gemini CLI), con tu propia suscripción. Gitoodo no necesita clave de API.
- Los tokens están solo en el almacén de secretos del sistema, nunca en un archivo ni en un registro.

## 1. Conecta tu cuenta

Instala Gitoodo como se describe en [Primeros pasos](doc:getting-started) y elige **Orquestador** en la introducción. Luego introduce la dirección de tu servidor y un token. Forgejo y Gitea no pueden preseleccionar los permisos del token mediante un enlace, así que el asistente de tokens abre la página de tokens de tu servidor y lista cada permiso con su nivel de acceso y el motivo. Configúralos, pega el token y haz clic en **Comprobar**. La lista completa por modo está en [Tokens de la forja](dev:forge-tokens) (inglés).

La configuración recomienda una **cuenta de worker** aparte, para que el historial de la forja muestre su nombre en lugar del tuyo. Si tu cuenta es administradora del servidor, Gitoodo puede crearla por ti en cuanto confirmes un resumen: una cuenta restringida con acceso de escritura exactamente a los repositorios que actives y un token solo con los permisos de worker. También puedes seguir trabajando con tu propia cuenta. Detalles: [Configuración del orquestador](dev:orchestrator-setup#2-account-and-token) (inglés).

## 2. Elige repositorios y etiquetas

Activa los repositorios en los que Gitoodo debe trabajar; al principio todos están desactivados. Antes de escribir nada, Gitoodo muestra para cada repositorio qué etiquetas conserva, renombra o crea. Nunca borra una etiqueta. A partir de ahí, las etiquetas reflejan el estado de cada issue: `ready`, `in-progress`, `in-review`, `needs-human` y las demás descritas en [Etiquetas](doc:labels).

También decides qué pasa con los issues que ya están abiertos: tratar solo los issues nuevos, dar por listos los existentes o revisarlos y preguntarte antes.

## 3. La copia local

Cada worker trabaja en su propio worktree de una copia local. Si falta la copia, Gitoodo la clona con la cuenta conectada en su propia carpeta de clones (`~/gitoodo/repos` por defecto), así que el ordenador no necesita ni una clave SSH ni un gestor de credenciales de git, ni siquiera para repositorios privados. Si el repositorio ya está en una carpeta tuya, indícasela a la configuración: Gitoodo entonces solo descarga cambios y añade sus propias ramas `gitoodo/…` y worktrees, y nunca cambia de rama, restablece ni limpia tu árbol de trabajo.

## 4. Activa el piloto automático

La configuración instala los servicios en segundo plano y activa el piloto automático. A partir de ahí, un issue queda listo cuando lo ha escrito alguien de confianza con una descripción completa, o cuando lleva la etiqueta `ready`; los issues de cualquier otra persona reciben primero una pregunta de aprobación. Por cada issue listo, el dispatcher arranca un worker en su propia rama, como `gitoodo/42-login-fix`. El interruptor de la fila del repositorio en la barra lateral vuelve a pausar el piloto automático.

## 5. Reglas de rama para la fusión

Gitoodo fusiona con la cuenta de fusión: la cuenta de worker o, si no hay ninguna, tu propia cuenta. En Forgejo y Gitea, abre **Ajustes → Ramas** y la regla de tu rama base:

- **Lista blanca de fusión:** si está activada, la cuenta de fusión debe estar en la lista. **Permitir la cuenta de fusión** en Gitoodo la añade; para ello necesitas derechos de administrador en el repositorio.
- **Comprobación de estado:** las comprobaciones indicadas deben coincidir con lo que tu CI notifica realmente en los pull requests. Una comprobación renombrada bloquea todas las fusiones.
- **Aprobaciones obligatorias:** entonces cada pull request espera a una persona. Gitoodo nunca aprueba su propio trabajo.
- **Bloquear la fusión si la rama está desactualizada:** no hay problema, Gitoodo pone la rama al día por sí mismo.

Cuando activas un repositorio, Gitoodo lee esta regla en el acto y nombra todo lo que detendría el piloto automático, junto con la acción que lo resuelve. Más en [Reglas de rama](dev:branch-rules) (inglés).

## Repositorios que solo permiten fast-forward

Algunos repositorios autoalojados solo permiten fusiones fast-forward. Gitoodo usa un estilo que tu repositorio permite; si el elegido no está permitido, toma el primero permitido entre squash, solo fast-forward, commit de fusión y rebase. Con solo fast-forward, hace rebase de una rama de worker desactualizada sobre la base, vuelve a esperar las comprobaciones y fusiona exactamente el commit comprobado. Un conflicto real nunca se fuerza: el pull request recibe un comentario con los archivos afectados y el issue te espera.

## Configura primero la CI

Sin ninguna comprobación, Gitoodo espera tres minutos a que aparezca una y luego fusiona. Por eso, dale al repositorio un job de CI que tu regla de rama exija, por ejemplo con Forgejo Actions o Gitea Actions. **Configurar proyecto** en los ajustes puede añadir un workflow inicial de control que completas con tus comprobaciones reales. Qué más debe cumplirse antes de una fusión está en [Fusión automática segura](doc:safe-auto-merge).

## Empezar

[Descarga Gitoodo](site:es/#download) y sigue [Primeros pasos](doc:getting-started) desde la instalación hasta el primer worker.
