## Estrategia de pruebas

- Comprueba los contratos, los riesgos importantes y las regresiones. Añade una prueba cuando proteja un comportamiento relevante.
- Ejecuta primero las pruebas unitarias rápidas. Reserva las pruebas costosas de extremo a extremo para flujos importantes o riesgos de integración que las pruebas más pequeñas no puedan cubrir.
- Cubre cada comportamiento en el nivel más bajo que resulte adecuado y evita duplicar la cobertura. Comprueba el comportamiento observable y los contratos públicos en lugar de los detalles de implementación.
- Mide la duración de la suite y mantén una respuesta rápida. Marca las pruebas inestables y corrige su causa en lugar de repetirlas hasta que pasen.

## CI

- Ejecuta las comprobaciones de bajo coste antes de fusionar. Ejecuta las más costosas solo cuando sean necesarias, después de fusionar o bajo demanda cuando corresponda.
- Limita los trabajos a las rutas afectadas. Los cambios que solo afectan a la documentación no requieren ni una compilación ni la suite completa.
- Usa cachés para las dependencias y los resultados de compilación reutilizables.
- Agrupa las fusiones sucesivas en una sola ejecución que cubra sus cambios acumulados.
- Indica qué comprobaciones se han omitido. Una ejecución omitida nunca debe figurar como exitosa.
- Usa nombres de estado claros que identifiquen la comprobación correspondiente.
