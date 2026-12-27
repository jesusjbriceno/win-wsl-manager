## 11. Aprovisionamiento integral y automatizado del entorno

El objetivo fundamental de Win WSL Manager es eliminar la necesidad de instalar y configurar manualmente las herramientas de desarrollo mediante la copia y ejecución sucesiva de comandos.

La aplicación deberá actuar como un motor de aprovisionamiento de estaciones de trabajo Windows + WSL2.

El usuario seleccionará un perfil, personalizará sus preferencias y autorizará un plan de instalación. A partir de ese momento, la aplicación deberá automatizar todas las operaciones técnicamente posibles.

### Alcance de la automatización

- Instalación y configuración de WSL2.
- Instalación de distribuciones Linux.
- Configuración de recursos y WSLg.
- Instalación de terminales como Ghostty y Gentle Shell GPUI, cuando sean compatibles.
- Instalación de fuentes, temas e iconos.
- Instalación y configuración de gestores de paquetes.
- Instalación de herramientas CLI.
- Configuración de Bash y otros shells.
- Instalación de SDK, runtimes y gestores de versiones.
- Instalación y configuración completa de Neovim.
- Instalación de plugins, servidores LSP, parsers Treesitter, formateadores, depuradores y adaptadores de pruebas.
- Aplicación de dotfiles.
- Configuración de variables de entorno y PATH.
- Creación de alias, funciones y atajos.
- Instalación de herramientas de bases de datos, contenedores e infraestructura.
- Creación de lanzadores y accesos directos.
- Generación de documentación personalizada según las herramientas instaladas.

### Motor de aprovisionamiento

Cada componente deberá disponer de una definición declarativa que permita establecer:

- Identificador y versión.
- Plataformas y distribuciones compatibles.
- Dependencias.
- Método de detección.
- Método de instalación.
- Método de configuración.
- Parámetros personalizables.
- Permisos necesarios.
- Archivos afectados.
- Comprobaciones posteriores.
- Procedimiento de actualización.
- Procedimiento de desinstalación.
- Procedimiento de recuperación.

El motor deberá resolver el orden de instalación según las dependencias.

Deberá admitir distintos mecanismos de instalación, como Winget, APT, Homebrew, NVM, npm, dotnet-install, Mason y otros adaptadores extensibles.

### Experiencia de instalación

El asistente deberá:

1. Analizar el equipo.
2. Detectar componentes existentes.
3. Seleccionar o importar un perfil.
4. Solicitar las preferencias necesarias.
5. Resolver dependencias.
6. Presentar un plan de instalación.
7. Crear las copias de seguridad necesarias.
8. Solicitar autorización.
9. Ejecutar el plan automáticamente.
10. Mostrar progreso y registros en tiempo real.
11. Gestionar reinicios y reanudar operaciones.
12. Validar el resultado.
13. Generar un informe del entorno instalado.

El usuario no deberá copiar y pegar comandos como parte del procedimiento habitual.

Cuando una operación requiera intervención manual, la aplicación deberá explicar el motivo, solicitar únicamente la intervención imprescindible y continuar después con el proceso.

### Instalaciones repetibles

El mismo perfil deberá poder aplicarse a distintos equipos compatibles.

La aplicación deberá detectar componentes ya instalados y evitar reinstalaciones innecesarias.

También deberá permitir reparar instalaciones incompletas, actualizar componentes individuales y aplicar nuevas versiones de un perfil sin reconstruir todo el entorno.

### Importación de entornos existentes

Debe existir un asistente capaz de analizar un entorno previamente configurado, como DevTop, e inventariar sus herramientas, versiones, configuraciones y dotfiles.

A partir de ese inventario, deberá facilitar la generación de un perfil reutilizable, excluyendo credenciales, secretos y datos personales.

### Criterio de éxito

Una persona con una instalación limpia de Windows deberá poder obtener un entorno equivalente a DevTop mediante Win WSL Manager, seleccionando un perfil y respondiendo a las preguntas imprescindibles, sin necesidad de seguir un tutorial manual de instalación de decenas de herramientas.

La automatización integral constituye el núcleo del producto. El widget, el catálogo de atajos, las guías y el administrador de herramientas son las interfaces que permitirán utilizar y mantener posteriormente ese entorno.
