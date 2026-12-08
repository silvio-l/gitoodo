import type { SiteCopy } from "./types";

export const es: SiteCopy = {
  meta: {
    title: "Gitoodo – Agentes de IA que trabajan tus issues (código abierto)",
    description:
      "Orquestador de código abierto para macOS y Windows: agentes de IA resuelven tus issues y hacen merge tras los checks exigidos. Forgejo, Gitea, GitHub, GitLab.",
  },
  nav: {
    label: "Navegación principal",
    skip: "Saltar al contenido",
    menu: "Menú",
    how: "Cómo funciona",
    features: "Funciones",
    faq: "FAQ",
    download: "Instalar",
    theme: {
      system: "Sistema",
      light: "Claro",
      dark: "Oscuro",
      switch: "Tema: {current}, cambiar a {next}",
    },
  },
  cta: {
    mac: "Descargar para macOS",
    windows: "Descargar para Windows",
    other: "Todas las descargas y sistemas",
    github: "Código en GitHub",
    note: "Gratis · Código abierto (MIT) · macOS (Apple Silicon) y Windows 10/11",
    meta: "Versión {version} · {size}",
    unsigned:
      "El instalador aún no está firmado, así que Windows puede avisar: elige «Más información» y luego «Ejecutar de todas formas».",
    windowsRemove:
      "Quitarlo en Configuración → Aplicaciones deja el servicio en segundo plano que configuraste, los ajustes y los tokens; la línea de desinstalación de Primeros pasos lo quita todo.",
    share: "Enviarme el enlace",
    shareSubject: "Gitoodo para el escritorio",
    shareText: "Gitoodo: agentes de programación que resuelven tus issues, hasta el merge.",
    install: {
      title: "O instálalo desde la terminal",
      tabs: "Comando de instalación para",
      mac: "macOS · Terminal",
      windows: "Windows · PowerShell",
      copy: "Copiar",
      copied: "Copiado",
      copyFailed: "No se pudo copiar. Selecciona el comando y cópialo tú.",
      what: "¿Qué hace?",
      checks: "Comprueba la suma SHA-256 y la firma antes de instalar.",
      windowsUnsigned:
        "El comando de PowerShell llegará cuando el instalador de Windows esté firmado. Hasta entonces, descarga el instalador de Windows.",
    },
  },
  hero: {
    eyebrow: "Orquestador de código abierto para agentes de programación con IA",
    headline: "Agentes de programación que resuelven tus issues, hasta el merge.",
    sub: "Gitoodo lanza tus agentes de programación para los issues listos y hace merge cuando pasan los checks que exige tu repo. Usas la sesión que ya tienes iniciada y respondes a sus dudas como tarjetas en la app.",
    worksWithLabel: "Funciona con",
    videoLabel:
      "Vídeo sin sonido: un issue queda listo, un agente lo toma, hace una pregunta, recibe la respuesta y se hace merge de la pull request.",
    videoPlay: "Reproducir vídeo",
    videoPause: "Pausar vídeo",
  },
  showcase: {
    label: "Vistas de la app",
    tabs: [
      {
        id: "orchestrate",
        tab: "Flujo",
        alt: "",
        caption: "Del issue listo al merge, en un vídeo corto sin sonido.",
      },
      {
        id: "overview",
        tab: "Resumen",
        alt: "El resumen: los merges, issues cerrados y respuestas de la semana, la ocupación de las plazas de workers y la actividad de las últimas semanas.",
        caption:
          "El resumen muestra tu semana en cifras: merges, respuestas, ocupación de workers y actividad.",
      },
      {
        id: "chat",
        tab: "Chat",
        alt: "El chat del orquestador con una tarjeta de propuesta que espera «Aplicar».",
        caption: "El chat propone cambios. No se escribe nada hasta pulsar «Aplicar».",
      },
      {
        id: "board",
        tab: "Todos los repos",
        alt: "«Todos los repos» → Issues: los issues abiertos de cada repo con estado, dependencias y pull requests.",
        caption: "«Todos los repos» lee el estado de tus issues y etiquetas.",
      },
      {
        id: "release",
        tab: "Versiones",
        alt: "La vista de versiones: para cada repositorio, la próxima versión con su progreso, las versiones posteriores y los issues sin versión.",
        caption:
          "Las versiones son los hitos de tu forja. El piloto automático trabaja primero en la próxima.",
      },
      {
        id: "questions",
        tab: "Para mí",
        alt: "«Para mí»: preguntas abiertas de los agentes con plazo y repo.",
        caption: "Cada pregunta abierta de un agente, con plazo y repo.",
      },
      {
        id: "steer",
        tab: "Sesiones",
        alt: "Las sesiones en «Todos los repos»: cada agente en marcha como mosaico, con terminal en directo, pausar, reiniciar y cancelar.",
        caption:
          "Cada sesión en marcha como mosaico: mirar, escribir en la terminal, dar instrucciones, pausar o reiniciar.",
      },
    ],
  },
  stage: {
    label: "Un proyecto de camino a la versión",
    release: "Próxima versión",
    steps: [
      {
        title: "Proyecto",
        text: "Describes en el chat qué quieres construir, o dejas que la IA te entreviste para concretarlo.",
      },
      {
        title: "Issues",
        text: "De ahí salen issues con dependencias y prioridades, planificados para la próxima versión.",
      },
      {
        title: "Triaje",
        text: "El modelo más pequeño fija tipo, prioridad y tamaño donde nadie lo ha hecho aún.",
      },
      { title: "Listo", text: "#41 estaba bloqueado por #38. Tras su merge, queda listo." },
      {
        title: "Agente",
        text: "Un agente trabaja el issue en su propia copia de trabajo (worktree) y abre la pull request.",
      },
      { title: "Merge", text: "Fusionado con el estilo de tu repo; worktree y rama desaparecen." },
    ],
  },
  features: {
    title: "Tus issues marcan el trabajo. Tú decides cuando surgen dudas.",
    intro:
      "Gitoodo no lleva un sistema de tickets propio. Lo que hay que hacer está en tus issues, y ahí acaba también cada resultado: como pull request, comentario o etiqueta.",
  },
  idea: {
    title: "En el chat hablas de lo que quieres construir.",
    text: "En el chat, el agente de programación que elegiste propone issues, etiquetas y comentarios como tarjetas. Gitoodo solo escribe el cambio en la forja cuando pulsas «Aplicar».",
    commands:
      "Con `/` ejecutas comandos como `/status` o `/pause`, con `#` issues y pull requests, con `@` repos y archivos. Si algo falla, `/doctor` revisa cuentas, servicios y agentes en una lista.",
    plan: "Un proyecto más grande lo divides junto con él: propone cada issue nuevo en su propia tarjeta, con título, texto y etiquetas. Si una idea aún está difusa, al crear una tarea la entrevista te hace unas cuantas rondas de preguntas y redacta con ello la descripción.",
    shotAlt: "El chat del orquestador con una tarjeta de propuesta que espera «Aplicar».",
  },
  forge: {
    title: "Lo que toca ahora ya está en tus issues.",
    text: "Gitoodo lee etiquetas, dependencias y prioridades y calcula qué issue está listo. Si hay ciclos en las dependencias, te avisa. Cuando Gitoodo se reinicia, vuelve a leer el estado de la forja.",
    releases:
      "Si planificas versiones, Gitoodo empieza por los issues de la próxima versión, junto con sus dependencias. Tus versiones siguen siendo hitos en tu forja. Al cerrarla revisas el plan; con tu OK, Gitoodo redacta las notas de la versión, crea la etiqueta y prepara un borrador de release.",
    labels:
      "Las etiquetas de estado `ready`, `in-progress`, `in-review`, `blocked`, `needs-human` y `stalled` las mantiene él mismo. Una barra por repo muestra cuánto de la próxima versión está hecho.",
    shotAlt:
      "«Todos los repos»: los issues abiertos de cada repo con estado, dependencias y pull requests.",
  },
  flow: {
    title: "Un agente para cada issue listo, hasta el merge.",
    text: "Solo intervienes cuando un agente pregunta o el Resolver no logra desatascar un issue. Si un issue falla, los demás siguen.",
    steps: [
      "Un agente arranca en su propio worktree. Dos agentes nunca toman el mismo issue.",
      "Si un agente se cuelga o fallan los checks, Gitoodo lo reinicia en la misma rama.",
      "Si un issue sigue atascado tras los reinicios o hay un conflicto de merge, el Resolver intenta una vez corregir la causa.",
      "La pull request se actualiza y se fusiona con el estilo que permite tu repo: squash, merge, rebase o fast-forward.",
      "Después Gitoodo limpia el worktree y la rama.",
    ],
    shotAlt: "Las sesiones: agentes en marcha por issue con pausar, reiniciar y terminal.",
  },
  steer: {
    text: "Puedes pausar, reiniciar o cancelar cualquier worker, priorizar un issue y pausar un repo; ⌘⇧H lo detiene todo. En cada worker te conectas a la terminal en marcha.",
    usage:
      "Para Claude Code, Codex y Gemini CLI con inicio de sesión de Google, Gitoodo muestra cuánto has gastado de la cuota de tu suscripción. A partir del 90 % (configurable) no inicia más workers con ese agente. Si uno de estos agentes usa una clave de API, fijas un presupuesto mensual y ves el coste estimado frente a él; detenerlo te toca a ti.",
    terminal:
      "Con ⌘⇧A abres una sesión de agente propia dentro de la app, en la copia de trabajo o en un worktree nuevo, o una terminal sin agente.",
  },
  questions: {
    title: "Si el agente necesita una decisión, te pregunta.",
    text: "Las dudas del agente aparecen como tarjeta en Gitoodo y como comentario en el issue. Su recomendación viene preseleccionada; respondes en la tarjeta con un clic o directamente en el issue.",
    details:
      "El contador de la bandeja muestra lo que te espera: preguntas, aprobaciones e issues atascados. Con «Hablar con la IA», Gitoodo redacta una respuesta que no llega al issue hasta que das tu OK.",
    shotAlt:
      "Una tarjeta de pregunta con dos opciones; la recomendación del agente viene preseleccionada.",
  },
  more: {
    title: "Lo que ayuda en el día a día",
    intro:
      "Configurar repos, pasar preguntas a otros, sumar más equipos al trabajo: lo que de otro modo sería trabajo manual o un script propio.",
    items: [
      {
        id: "agents",
        title: "El agente que tú elijas, también en local",
        text: "Para el chat, el triaje y los workers eliges un agente y un modelo para cada uno. Con OpenCode y Pi también funcionan modelos locales, y con ACP, otros agentes.",
      },
      {
        id: "forward",
        title: "Preguntas a la persona adecuada",
        text: "Una pregunta la pasas a una persona de confianza, y las reglas por repo la envían directamente allí según la etiqueta. En Slack, Teams o Matrix se menciona a quien tiene que responder.",
        alt: "El diálogo «Reenviar» con la selección de una persona.",
      },
      {
        id: "merge",
        title: "Estilo de merge a tu elección",
        text: "Squash, merge, rebase o fast-forward, para todos los repos o para cada uno. Gitoodo mantiene la rama al día antes del merge.",
        alt: "El ajuste del estilo de merge con las cuatro opciones.",
      },
      {
        id: "setup",
        title: "Listo para empezar sin scripts",
        text: "La configuración inicial comprueba que tu agente tenga la sesión iniciada, conecta la cuenta y activa el orquestador en los repos elegidos. El asistente de configuración crea las etiquetas que faltan, muestra los ajustes del repo pendientes y solo traslada las etiquetas antiguas tras una vista previa.",
        alt: "El asistente de configuración con una lista de comprobación para un repo.",
      },
      {
        id: "accounts",
        title: "Varias cuentas, tokens en el llavero",
        text: "Varias cuentas por forja, también autoalojadas. El asistente de tokens indica exactamente los permisos que necesita el modo. Si el sistema pide autorización, Gitoodo muestra «Permitir acceso».",
        alt: "La lista de cuentas con dos forjas y el asistente de tokens.",
      },
      {
        id: "memory",
        title: "Una memoria para todos los repos",
        text: "Lo que se repite, como la forma en que quieres que se resuelva algo, Gitoodo lo guarda como una nota breve y se lo pasa a los workers a los que les sirve. Lo que proponen los workers solo cuenta tras tu OK.",
      },
      {
        id: "intake",
        title: "Contribuciones externas, en bloque",
        text: "Gitoodo reúne los issues de desconocidos para que los apruebes, con un sí o un no para cada uno. Los issues de autores de confianza con descripción cuentan directamente como listos; un no cierra el issue.",
      },
      {
        id: "hosts",
        title: "El segundo ordenador también trabaja",
        text: "Los workers también se ejecutan por SSH en otros Mac, PC o equipos Linux. Gitoodo comprueba la clave del host, y los tokens de la forja se quedan en el equipo principal.",
      },
      {
        id: "automations",
        title: "Trabajo que empieza solo",
        text: "Las automatizaciones lanzan un prompt según un horario o ante un evento. Además hay nueve reglas integradas por repo, cada una desactivable por separado.",
      },
      {
        id: "reviews",
        title: "Los comentarios de revisión van al agente",
        text: "Si un revisor de confianza pide cambios en la pull request, el worker se reinicia en la misma rama y repasa cada punto. Tras tres rondas, Gitoodo te pregunta.",
      },
      {
        id: "phone",
        title: "Responder preguntas desde el móvil",
        text: "La app de Gitoodo para iPhone y Android, emparejada una vez con un código QR, muestra «Para mí», responde tarjetas, activa o pausa el piloto automático de cada repo y te avisa de preguntas nuevas. Cifrado de extremo a extremo hasta tu propio ordenador y desactivado de fábrica.",
      },
      {
        id: "halt",
        title: "Detenerlo todo de un golpe",
        text: "⌘⇧H detiene todos los workers, y Gitoodo deja de escribir en la forja. Al reanudar, cada repo vuelve a estar como estaba.",
      },
    ],
  },
  versus: {
    title: "Lo que Gitoodo hace por ti",
    intro:
      "Comparado con un agente que lanzas tú mismo en la terminal y con el gestor de issues por sí solo.",
    feature: "Tarea",
    self: "Lanzar el agente tú mismo",
    tracker: "Solo el gestor de issues",
    yes: "Sí",
    no: "No",
    rows: [
      {
        label: "Arranca un agente para cada issue listo",
        self: "Uno a uno, a mano",
        tracker: "",
      },
      {
        label: "El siguiente issue sale de las dependencias, la prioridad y el plan de versiones",
        self: "",
        tracker: "Lo ordenas tú",
      },
      {
        label: "Las preguntas del agente te llegan como tarjeta con recomendación",
        self: "Solo en la terminal abierta",
        tracker: "Como comentario",
      },
      {
        label: "Un worktree propio por issue, que después se limpia",
        self: "A mano",
        tracker: "",
      },
      {
        label: "Merge con el estilo que permite tu repo",
        self: "A mano",
        tracker: "A mano",
      },
      {
        label: "Merge solo tras los checks y las revisiones obligatorios",
        self: "A mano",
        tracker: "A mano",
      },
      {
        label: "El estado está en tus issues",
        self: "",
        tracker: "Sí",
      },
    ],
  },
  privacy: {
    appLink: "Privacidad de la app",
  },
  contact: {
    launcher: "Escribir a Silvio y Maik",
    greetingTitle: "¡Hola!",
    greetingText: "¿Dudas sobre Gitoodo o algo que no funciona? Escríbenos aquí mismo.",
    greetingFrom: "Silvio y Maik, que desarrollan Gitoodo",
    greetingDismiss: "Cerrar el saludo",
    title: "Escríbenos",
    intro: "Tu mensaje nos llega por correo y no se publica.",
    close: "Cerrar",
    category: "¿De qué se trata?",
    categories: { problem: "Problema", idea: "Idea", other: "Otro" },
    message: "Mensaje",
    messageHint: "No incluyas tokens ni credenciales.",
    email: "Correo para responderte (opcional)",
    emailHint: "Sin dirección no podemos responderte.",
    privacy:
      "Enviamos tu mensaje, la categoría, tu dirección si la indicas, y el idioma y la ruta de esta página.",
    privacyLink: "Privacidad",
    send: "Enviar",
    again: "Nuevo mensaje",
    noScript: "Sin JavaScript, escríbenos por correo:",
    mailFallback: "También puedes escribirnos por correo:",
    status: {
      sending: "Enviando …",
      sent: "Gracias, tu mensaje ha llegado. Referencia: {reference}",
      sentNoReference: "Gracias, tu mensaje ha llegado.",
      invalidMessage: "Escribe primero unas palabras.",
      invalidEmail: "Introduce una dirección de correo válida o deja el campo vacío.",
      rateLimited:
        "Ahora mismo llegan demasiados mensajes. Vuelve a intentarlo dentro de {time}; tu texto se conserva.",
      rejected: "El mensaje no se aceptó. Revisa los datos y envíalo de nuevo.",
      tooLong: "El mensaje es demasiado largo. Acórtalo, por favor.",
      unavailable:
        "El envío no funciona en este momento. Tu texto se conserva; inténtalo dentro de {time}.",
      unreachable: "Ahora mismo no se puede enviar desde aquí. Tu texto se conserva.",
    },
  },
  legal: {
    title: "Privacidad: sitio web y app para móvil",
    description:
      "Qué datos tratan el sitio web y la app para móvil de Gitoodo: alojamiento, descargas, formulario de contacto, estadísticas propias sin cookies con Matomo y una app para móvil sin cuenta ni rastreo.",
    back: "← Volver a la página principal",
    intro:
      "Esta página describe qué datos se tratan cuando visitas el sitio web de Gitoodo y cuando usas la app para móvil. La app de escritorio tiene su propio documento, más abajo. La versión alemana de esta página es la vinculante.",
    controllerTitle: "Responsable",
    controllerText: "El responsable de este sitio web y de la app para móvil es:",
    hostingTitle: "Alojamiento",
    hostingText:
      "El sitio web es estático y se sirve con GitHub Pages, un servicio de GitHub Inc. (EE. UU.). Al cargar una página, GitHub trata los datos de acceso técnicamente necesarios: dirección IP, hora, dirección solicitada e identificador del navegador. La base jurídica es el art. 6.1.f del RGPD (interés legítimo en un sitio web accesible). Las transferencias a EE. UU. están cubiertas por el Marco de Privacidad de Datos UE-EE. UU. y por cláusulas contractuales tipo (art. 46.2.c del RGPD). Las fuentes, imágenes y scripts se sirven desde este mismo sitio; no se usa ninguna CDN.",
    releasesTitle: "Descargas",
    releasesText:
      "Los botones de descarga llevan a los instaladores en GitHub (`github.com`). Solo cuando pulsas uno, tu navegador descarga el archivo de GitHub; GitHub recibe entonces tu dirección IP y el identificador del navegador. La base jurídica es el art. 6.1.f del RGPD. La página en sí no consulta nada a GitHub al cargarse.",
    analyticsTitle: "Estadísticas con Matomo",
    analyticsWhat:
      "Para entender quién visita el sitio web y qué le resulta útil, usamos el software de código abierto Matomo. Registra la dirección IP acortada en dos bytes, el navegador, el sistema operativo, el tipo de dispositivo, la resolución de pantalla y el idioma del navegador, el país y la región que se derivan de ellos, la página de la que vienes, los datos de campaña del enlace (como `utm_campaign`) y las páginas visitadas con idioma, hora y duración. También registra eventos sin contenido: clics en descarga, código fuente, apoyo y otros botones, un cambio de idioma, qué secciones aparecieron en pantalla, qué entradas de las FAQ se abrieron, si se reprodujo el vídeo, que se envió un mensaje de contacto (solo su categoría) y métricas técnicas de carga (Core Web Vitals).",
    analyticsWhere:
      "Matomo funciona en nuestro propio servidor (`matomo.silvio-und-maik.de`) en netcup GmbH, en Alemania. Los datos no se ceden a terceros. No se crean perfiles ni hay seguimiento entre dispositivos; solo se evalúan en conjunto.",
    analyticsCookies:
      "Aquí Matomo no instala cookies ni lee nada de tu dispositivo. Por eso, según el § 25 de la TDDDG alemana, no hace falta consentimiento y no hay banner de cookies. La base jurídica es el art. 6.1.f del RGPD, nuestro interés legítimo en mejorar el sitio web y la app según las necesidades. Matomo no evalúa la opción Do Not Track del navegador; puedes oponerte con el campo de abajo.",
    analyticsRetention:
      "Los datos sin procesar se borran a los 180 días. Después solo quedan informes agregados sin datos personales.",
    analyticsOptOut:
      "Puedes oponerte en cualquier momento (art. 21 del RGPD) desmarcando la casilla del campo siguiente. Para que la oposición funcione, Matomo guarda en tu navegador la cookie `mtm_consent_removed` para este sitio. Si la borras, vuelves a contar.",
    analyticsOptOutFallback:
      "No se pudo cargar el campo de oposición, por ejemplo porque JavaScript o la dirección de Matomo están bloqueados. Mientras sea así, tampoco se registra nada. También puedes oponerte por correo electrónico.",
    storageTitle: "Almacenamiento en el navegador",
    storageText:
      "Si eliges un idioma (en la cabecera o al pie de la página), el sitio web recuerda esa elección en el almacenamiento local de tu navegador (`gitoodo.site.language`), para que la página principal se abra en ese idioma la próxima vez. La entrada no sale de tu dispositivo y es necesaria para esta función (§ 25.2.2 de la TDDDG). El formulario de contacto no guarda nada en tu navegador salvo una marca de que ya viste o cerraste el saludo junto al botón de contacto (`gitoodo.site.contact.greeted`), para que no vuelva a aparecer en cada visita. Tu borrador solo existe mientras la página está abierta. Si eliges «Claro» u «Oscuro» en la cabecera, el sitio lo recuerda en `gitoodo-theme` para que la página se vea así en tu próxima visita; «Sistema» borra la entrada. Tampoco sale de tu dispositivo y solo sirve para esta función.",
    contactTitle: "Formulario de contacto",
    contactText:
      "Con el botón redondo de la parte inferior de la página puedes escribirnos. Solo al pulsar «Enviar» tu navegador envía tu mensaje, la categoría elegida, tu dirección de correo si la indicas, y el idioma y la ruta de la página a nuestro relay (`relay.silvio-und-maik.de`). La base jurídica es el art. 6.1.b y f del RGPD: atender tu consulta.",
    contactPath:
      "El relay funciona en netcup GmbH en Alemania detrás de Cloudflare (el tráfico pasa por la red de Cloudflare) y reenvía el mensaje por correo, a través de su proveedor de correo, a nuestro buzón; tu dirección pasa a ser la dirección de respuesta. El relay no guarda el contenido. Para evitar abusos cuenta durante una hora las solicitudes por dirección IP cifrada con hash, y solo registra el identificador del remitente, la hora, la referencia, el resultado, el tamaño y un hash de tu dirección IP con una sal que cambia cada día; este registro se borra a los 14 días. El correo permanece en nuestro buzón hasta que el asunto queda resuelto.",
    appTitle: "La app",
    appText:
      "La app de escritorio es independiente de este sitio web. No necesita cuenta, sus tokens se quedan en el llavero del sistema y envía estadísticas de uso anónimas, sin cookies, a nuestro propio servidor en la UE: activadas de fábrica, nunca con nombres de repos, contenidos ni tokens, y desactivables en cualquier momento, ya en la configuración inicial o en Ajustes → General. Los detalles están en el documento de privacidad de la app.",
    phoneTitle: "La app para móvil",
    phoneText: [
      "La app de Gitoodo para iPhone y Android (`de.gitoodo.app.mobile`) te muestra las preguntas de tu propia app de escritorio de Gitoodo y le envía tus respuestas. No necesita cuenta ni incluye estadísticas, publicidad ni rastreo; lo que el escáner comunica a Google en Android se explica más abajo.",
      "Vinculas la app una sola vez escaneando el código QR que muestra tu app de escritorio; sin cámara, también puedes escribir la dirección que aparece debajo. La app intercambia preguntas y respuestas con ese ordenador a través de tu red local: acepta únicamente direcciones de la red local, nunca pasa por un proxy y cada petición va cifrada de extremo a extremo (X25519, HKDF-SHA256, ChaCha20-Poly1305). Quien escuche en la red solo ve datos cifrados. El sistema te pide una vez acceso a la red local. Se transmiten las preguntas que tu ordenador muestra en «Preguntas para mí» (con cuenta, repositorio, número, título y contenido), tus respuestas, comentarios y acciones, la lista de tus repositorios con el estado del piloto automático y sus sesiones en curso, y un nombre de dispositivo genérico como «iPhone · App», con el que tu ordenador identifica el móvil. La app de escritorio publica tus respuestas como comentarios con tu cuenta en tu forja, cuya política de privacidad se aplica allí.",
      "En el móvil la app guarda solo tres cosas. La vinculación (dirección y nombre del ordenador, un ID de dispositivo y la clave) está en el almacén seguro del sistema: en el llavero de iOS, sin sincronizar, o en Android cifrada con una clave del Android Keystore. El archivo `seen.json` de la carpeta de datos de la app anota, de los elementos que ya te ha mostrado, solo cuenta, repositorio, número y el inicio de la espera, para no avisarte dos veces de la misma pregunta; no contiene títulos ni contenidos. Y el almacenamiento de la vista de la app recuerda si activaste las notificaciones o las dejaste para más tarde (`gitoodo.mobile.notify`). Las preguntas y respuestas solo se muestran; la app no las guarda.",
      "La app usa la cámara solo para escanear el código de vinculación y solo después de que lo permitas. Las imágenes se analizan en el dispositivo y no se guardan ni se envían. En iOS es el propio sistema el que lee el código. En Android lo hace Google ML Kit a través de los servicios de Google Play; según Google (developers.google.com/ml-kit/android-data-disclosure), ML Kit envía a Google, de forma cifrada, información del dispositivo y de la app, identificadores del dispositivo o de la instalación, métricas de rendimiento y códigos de error con fines de diagnóstico y análisis de uso. La base jurídica es el art. 6.1.f del RGPD (nuestro interés legítimo en un escáner fiable). Si prefieres no usar la cámara, escribe la dirección.",
      "Las notificaciones están desactivadas hasta que las activas en la app y el sistema lo permite. Mientras el sistema permite que la app siga en segundo plano, esta consulta al ordenador vinculado cada 15 segundos y retira las notificaciones de asuntos resueltos. Si el ordenador no admite notificaciones push, la app usa esas consultas para avisarte localmente de nuevas preguntas y solicitudes de aprobación. Si admite notificaciones push, tu móvil registra su token de dispositivo en el servidor de retransmisión y se lo entrega al ordenador vinculado. El ordenador envía las notificaciones a través de ese servidor al servicio de notificaciones de Apple (APNs) en iOS o a Firebase Cloud Messaging (FCM) en Android. FCM utiliza un identificador de instalación. El servidor utiliza el token para la entrega y después lo descarta. Si activas los detalles de la pregunta, el ordenador los cifra para tu móvil. El servidor solo ve esos detalles cifrados y no puede leer el texto de la pregunta. Lo que aparece en la pantalla de bloqueo lo decides en los ajustes del sistema. La vibración y los sonidos de confirmación se generan localmente en el móvil.",
      "La app se obtiene en el App Store de Apple o en Google Play. Lo que se genera allí al descargarla (cuenta, compra, instalación) lo tratan Apple o Google como responsables propios según sus políticas de privacidad. Si en los ajustes del sistema compartes informes de errores con los desarrolladores, las tiendas pueden facilitarnos esos informes.",
      "«Desvincular en este móvil» borra la vinculación del móvil; «Desvincular» en los ajustes de la app de escritorio la anula en el ordenador. Al desinstalar la app, el sistema borra sus datos; en iOS la entrada del llavero puede sobrevivir a la desinstalación, así que desvincula antes.",
    ],
    rightsTitle: "Tus derechos",
    rightsText:
      "Tienes derecho de acceso, rectificación, supresión, limitación del tratamiento, portabilidad y oposición. También puedes presentar una reclamación ante una autoridad de protección de datos. Para cualquier solicitud basta con un correo a la dirección de arriba.",
    imprint: "Aviso legal",
    updated: "Última actualización: noviembre de 2026",
  },
  faq: {
    title: "Preguntas frecuentes",
    items: [
      {
        q: "¿Qué aporta Gitoodo además de mi CLI de programación?",
        a: "Todo lo que rodea al agente: Gitoodo lo lanza para los issues listos, tiene en cuenta dependencias y versiones, da a cada issue su propio worktree, reúne las dudas como tarjetas, reinicia las ejecuciones que se cuelgan y hace merge tras los checks y revisiones exigidos. Issues, pull requests y resultados se quedan en tu forja.",
      },
      {
        q: "¿Cuánto cuesta Gitoodo?",
        a: "La app, nada: tiene licencia MIT e incluye todo lo que describe esta página. Los workers funcionan con el acceso de tu agente de programación, que ya tienes; apoyar a Gitoodo es voluntario.",
      },
      {
        q: "¿Qué plan necesito? ¿Necesito una clave de API?",
        a: "Ninguno en concreto: Gitoodo inicia la línea de comandos de tu agente con el acceso que ya te funciona, sea una suscripción, una clave de API configurada en el propio agente o un modelo local con OpenCode o Pi. Gitoodo nunca te pide una clave de API. El onboarding comprueba antes que el agente esté instalado y con la sesión iniciada.",
      },
      {
        q: "¿Cuánta cuota de mi agente consumen los workers?",
        a: "Lo mismo que cualquier sesión que inicies tú, porque usan el mismo acceso. De fábrica trabajan como máximo dos workers a la vez. Con Claude Code, Codex y Gemini CLI con inicio de sesión de Google, Gitoodo no inicia workers nuevos a partir del 90 % de la cuota; los que están en marcha siguen. Para agentes con clave de API fijas un presupuesto mensual. Todo esto se cambia en los ajustes.",
      },
      {
        q: "¿Qué agentes de programación puedo usar?",
        a: "Claude Code, Codex, Gemini CLI, OpenCode, Pi y cualquier agente que hable ACP; con OpenCode y Pi, también modelos locales. Todos salvo Pi pueden llevar el chat del orquestador. En los ajustes eliges el agente y el modelo para cada paso.",
      },
      {
        q: "¿Es seguro el merge automático? ¿Quién revisa el código?",
        a: "Las condiciones de merge las fija tu repositorio: Gitoodo espera los checks y las revisiones que exige. Sin CI, Gitoodo hace merge por defecto tras una espera de tres minutos, así que configura primero la CI. Puedes retener o vetar cualquier pull request y pausar un repositorio o todo. Los issues de personas en las que no confías solo inician un worker tras tu aprobación. Si un issue se atasca, por ejemplo por un conflicto de merge, primero intenta desatascarlo el Resolver y, si no lo logra, te llega como pregunta; los demás siguen.",
      },
      {
        q: "¿Qué puede hacer un worker en mi equipo?",
        a: "De fábrica, un worker trabaja sin pedir permisos, porque no hay nadie delante para concederlos; a cambio, solo le llega texto de personas de confianza. Para repositorios donde hay más en juego, por ejemplo los públicos, activa «Workers con comprobación de permisos»: entonces se aplican las comprobaciones de permisos y el sandbox del propio agente. Los workers de OpenCode y Pi solo se ejecutan en repositorios sin comprobación de permisos.",
      },
      {
        q: "¿Funciona con un agente que inicio yo mismo?",
        a: "Sí. Copia las instrucciones del skill en el archivo de instrucciones de tu repositorio, por ejemplo `AGENTS.md`. Así ese agente también pregunta en el formato de preguntas y Gitoodo muestra su pregunta como tarjeta. El skill y el formato de preguntas están enlazados al pie de la página.",
      },
      {
        q: "¿Tengo que escribir yo cada issue?",
        a: "No. Escribe los issues tú en tu forja o en la vista de un repositorio, o describe en el chat lo que quieres construir: propone cada issue en su propia tarjeta y lo crea en cuanto pulsas «Aplicar». En ambos casos, un agente recoge el issue en cuanto está listo. Los agentes también pueden proponer issues de seguimiento para trabajo que encuentran por el camino; también entran en la cola, o esperan tu aprobación si lo activas para el repositorio.",
      },
      {
        q: "¿Dónde se ejecutan Gitoodo y mis agentes?",
        a: "Gitoodo lanza los agentes en tus equipos; si el modelo que hay detrás corre en local o en el proveedor lo decide el acceso de tu agente. El estado está en tu forja, no necesitas una cuenta de Gitoodo y tus tokens se quedan en el llavero del sistema. La app envía estadísticas de uso anónimas a nuestro propio servidor en la UE: activadas de fábrica, sin cookies, nunca con nombres de repos, contenidos ni tokens, y desactivables en cualquier momento.",
      },
      {
        q: "¿Qué pasa con mi trabajo si Gitoodo desaparece?",
        a: "Se queda donde está. Issues, etiquetas, pull requests y código están en tu forja y en tus repositorios Git, no en Gitoodo; la app lee su estado de ahí en cada inicio. El código fuente tiene licencia MIT, y no hay ninguna cuenta que se pueda cerrar.",
      },
      {
        q: "¿Qué forjas son compatibles?",
        a: "Forgejo, Gitea, GitHub y GitLab, también autoalojadas y con varias cuentas.",
      },
      {
        q: "¿En qué sistemas funciona Gitoodo?",
        a: "En macOS con Apple Silicon y en Windows 10/11. Los Mac con Intel no son compatibles. Todavía no hay app para Linux. Aun así, los equipos Linux trabajan como workers por SSH o ejecutan el orquestador sin pantalla como servidor, configurado desde la línea de comandos; en ambos casos, con un `gitoodo` compilado por ti. La app está en seis idiomas, el árabe de derecha a izquierda, en claro y oscuro, y se maneja por completo con el teclado.",
      },
      {
        q: "¿Está Gitoodo en la App Store o en Microsoft Store?",
        a: "Todavía no. Hay una versión para las tiendas preparada, pero por el sandbox de la tienda solo puede responder preguntas y mostrar lo que te espera: lanzar agentes y hacer merge solo funciona con la descarga de esta página.",
      },
    ],
  },
  final: {
    title: "Dale a Gitoodo el siguiente issue.",
    sub: "Gratis y de código abierto, para macOS (Apple Silicon) y Windows 10/11. Issues, pull requests y código se quedan en tu forja.",
    version: "Versión {version}",
    installLabel: "Para desarrolladores: compilarlo tú mismo",
    installNote:
      "Necesitas Git, Rust (stable), Node.js (LTS) y los requisitos de Tauri 2 de tu sistema. En Windows, ejecuta la línea `bash` en Git Bash. La app terminada queda en `target/release/bundle/`.",
    installLink: "Instrucciones completas",
  },
  soon: {
    nav: "Avísame",
    badge: "Muy pronto",
    title: "La primera versión está en camino.",
    text: "Gitoodo aún no está publicado. Estamos terminando la primera versión para macOS y Windows, y con ella el código fuente será público bajo licencia MIT. Déjanos tu correo y te escribiremos una sola vez cuando esté disponible.",
    notify: "Avísame cuando salga",
    message: "Avísenme cuando Gitoodo esté disponible, por favor.",
    note: "Muy pronto · Gratis · Código abierto (MIT) desde la primera versión · macOS (Apple Silicon) y Windows 10/11",
  },
  languageHint: {
    text: "Esta página también está disponible en español.",
    dismiss: "Cerrar aviso",
  },
  footer: {
    tagline:
      "Orquestador para agentes de programación, dirigido desde los issues y pull requests de tu forja.",
    product: "Producto",
    docs: "Docs",
    community: "Comunidad",
    legal: "Legal",
    changelog: "Cambios",
    issues: "Informar de un error",
    discussions: "Debates",
    guide: "Documentación",
    spec: "Formato de preguntas",
    skill: "Skill para agentes",
    imprint: "Aviso legal",
    privacy: "Privacidad",
    contact: "Contacto",
    license: "Licencia MIT",
    trademarks:
      "GitHub, GitLab, Forgejo y Gitea, así como sus logotipos, son marcas de sus respectivos titulares. Solo indican con qué forjas funciona Gitoodo y no implican ningún respaldo. Logotipo de Forgejo: Caesar Schinas, {license}.",
    language: "Idioma",
    support: "Apóyanos",
  },
};
