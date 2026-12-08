# Privacidad

Gitoodo se ejecuta en tu ordenador y habla con los servidores que configuras. Esta página resume lo que eso significa en la práctica; el texto vinculante es la [política de privacidad](site:privacy/).

## Tus tokens

Los tokens de forja viven solo en el almacén de secretos del sistema (Llavero de macOS, Administrador de credenciales de Windows, Secret Service). Los servicios sin interfaz los leen de las credenciales de systemd o del entorno del servicio. Nunca se escriben en archivos de ajustes, registros ni mensajes de error, y la interfaz de la app nunca los ve: todo el acceso a la red se ejecuta en el núcleo Rust de la app.

## Qué conexiones establece Gitoodo

- **Tus forjas.** Sincronizar issues, pull requests y etiquetas con los servidores Forgejo, Gitea, GitHub o GitLab que añadiste.
- **Notificaciones de chat** (opcional). Solo al webhook que configures.
- **Comentarios.** Solo cuando pulsas **Enviar** en el diálogo de comentarios. Tu texto y la categoría se envían siempre; los detalles técnicos, los registros, las capturas de pantalla y una dirección de respuesta solo si así lo eliges para ese mensaje, con una vista previa antes.
- **Estadísticas de uso anónimas.** Activadas por defecto; se pueden desactivar en el último paso de la introducción y en cualquier momento en Ajustes → General. No se envía nada antes de terminar la introducción, y nunca contienen nombres de repositorios o cuentas, contenidos, tokens ni direcciones de servidores.

Cada conexión con su destino y su contenido figura en el [inventario de red](dev:network-inventory).

## Agentes y workers

Los workers y el chat del orquestador ejecutan las CLI de agentes en tu equipo (o en hosts que añadas por SSH) con tu propia suscripción. Lo que esos agentes envían a sus proveedores se rige por las condiciones del proveedor; Gitoodo no añade ninguna clave de API ni ningún proxy.

## Estas páginas

La documentación es estática: sin seguimiento, sin cookies y sin peticiones de terceros. La búsqueda se ejecuta en tu navegador sobre un índice que viene con las páginas.

## Más

- [Política de privacidad](site:privacy/) del sitio web y de la app
- [Política de privacidad en el repositorio](dev:privacy-policy), con los detalles del relé de comentarios
- [Inventario de red](dev:network-inventory)
