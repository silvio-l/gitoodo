<!-- after: lead -->

**Todos los repos** muestra todos tus repositorios en un solo lugar y se divide en subpáginas. En modo orquestador son **Sesiones**, **Issues** y **Versión**; en modo directo, **En curso**, **Issues** y **Pull requests**. El resumen con sus estadísticas no es una de ellas: es la página de inicio, en la que se abre la app; vuelves a ella con la primera entrada de la navegación, **Resumen**, o con el logotipo de Gitoodo arriba a la izquierda. Gitoodo recuerda la última subpágina que usaste y la abre de nuevo, también tras un reinicio. Si cerraste la ventana en la vista de un repositorio, la app vuelve a abrirse allí. Al hacer clic en un issue en cualquier parte de **Todos los repos** se abren sus detalles: repositorio, estado, etiquetas, prioridad, de qué depende, hito, quién trabaja en él y, si pertenece a la próxima versión, por qué.

<!-- after: now -->

Solo en modo directo: la página muestra lo que te necesita: cuántas preguntas esperan en **Para mí**, los contadores **Pregunta abierta**, **Bloqueado**, **CI en rojo** y **Estancado** (un clic filtra la lista en **Issues**), el rendimiento reciente y un enlace a los pull requests abiertos.

<!-- after: work -->

**Issues** lista todos los issues y pull requests de tus repositorios activados. En modo orquestador se agrupan por repositorio: **Buscar en todos los repos** encuentra elementos por texto, **Filtros** acota la lista por repositorio, estado o etiqueta, y **Quitar filtros** vuelve a mostrar todo. En una ventana grande, la lista y los detalles del elemento seleccionado quedan lado a lado.

Sobre la lista, los **Filtros rápidos** muestran con un clic lo que antes tenía páginas propias: **Fusiones retenidas** (cada pull request que retuviste o vetaste, con **Liberar** al lado), **Comprobaciones fallidas**, **Bloqueado**, **Estancado** y **A continuación**. Cada uno indica su número y solo aparece si encuentra algo; conserva los repositorios elegidos y la búsqueda, y un segundo clic lo quita.

En modo orquestador, cada fila lleva las acciones que corresponden a su estado: **Terminal** para un worker en marcha; **Pausar** (o **Continuar**), **Reiniciar** o **Cancelar** para dirigir a un worker (cancelar y reiniciar piden confirmación antes); **Priorizar** para pasar un issue listo al principio de la cola; y **Controlar fusión** para retener o vetar el pull request de un issue en revisión. En modo directo, **Agrupar por** cambia entre **Estado**, **Repo**, **Cuenta**, **Números** (una tabla de cifras; haz clic en un número para abrir la lista filtrada) y **Te necesita**.

<!-- after: pulls -->

Solo en modo directo: todos los pull requests abiertos de tus repositorios, agrupados por repositorio. Cada uno muestra si sus comprobaciones han pasado, han fallado (con el nombre de la primera comprobación fallida), están en curso o faltan, si se puede fusionar o tiene un conflicto, y qué issues cierra. Los pull requests que requieren atención destacan, y **En curso** los cuenta. Un clic abre el pull request en la forja.

<!-- after: release -->

**Estado de la versión por repositorio** muestra hasta dónde llega la próxima versión de cada repositorio y qué queda abierto en ella. **Copiar resumen** copia el plan de la versión como texto; con **Adjuntar un enlace a Gitoodo** termina con un enlace a Gitoodo.

<!-- after: sessions -->

**Sesiones** muestra las sesiones en curso de todos los repositorios como mosaicos en vivo que se hacen más pequeños cuantos más hay; un clic amplía uno a todo el ancho. A su lado está la **Cola**: los issues listos de todos los repositorios en el orden en que los toma el piloto automático, cada uno con su repositorio y número. La vista del repositorio muestra lo mismo para un solo repositorio.

En un mosaico ampliado el terminal llena la vista y solo él se desplaza. Sigue la salida nueva; si te desplazas hacia arriba se queda quieto, e **Ir a lo último** te devuelve abajo. Haz clic en el terminal y escribes directamente en la línea de entrada del agente: todas las teclas, también Esc, Tab y Ctrl-C, van al agente, nada a la forja. Copiar: ⌘C en macOS (allí Ctrl-C va al agente); en Windows y Linux, Ctrl-C con texto seleccionado o Ctrl-Mayús-C. Un clic fuera o Mayús-Esc sale del terminal; fuera de él, Esc vuelve a todas las sesiones. Una instrucción de Gitoodo espera mientras el terminal tenga una entrada a medias: envíala o bórrala.

Una sesión (un **worker**) es una sesión de programación con IA que Gitoodo ha arrancado para un issue y que está en marcha ahora, en este dispositivo o en un equipo worker indicado en la fila. Solo los workers cuentan en esta página y en el número de la pestaña. **En otros equipos** lista los issues que otro equipo, conocido por su nombre, mantiene con una reserva todavía válida. El mosaico **Plazas de workers** del resumen cuenta los mismos workers. Las acciones de fila son las mismas que en **Issues**: **Terminal** abre el terminal en vivo (macOS y Linux) y **Desconectar** lo abandona mientras el worker sigue en marcha; **Pausar** detiene al agente con suavidad: termina el paso en curso y espera, el mosaico dice «En pausa» y Gitoodo no lo reinicia como atascado mientras tanto; **Continuar** le deja seguir. **Reiniciar** pone un agente nuevo en el mismo issue y en el mismo worktree, **Cancelar** termina la sesión y devuelve el issue a la cola. Un mosaico ampliado en la vista de un repositorio lleva los mismos botones.

**Huérfanas** son los issues que aún llevan «en curso» pero para los que no se ejecuta ningún worker, por ejemplo porque el dispatcher se detuvo mientras los workers estaban en marcha. Cada fila indica el motivo: **sin reserva**, **reserva caducada**, **worker terminado** (el dispatcher de este equipo lo había tomado) o **reserva sin equipo conocido**. Los issues huérfanos no ocupan ningún hueco de worker y no retrasan nada, pero no vuelven a la cola por sí solos. En su próximo arranque, el dispatcher libera los issues de sus propios workers terminados. Elige los demás uno a uno, por repositorio o todos a la vez, y vuelve a ponerlos en «listo» con **Restablecer**, tras una confirmación. Gitoodo lee cada issue de nuevo para ello y no lo toca si se ejecuta un worker para él.
