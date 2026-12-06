# YAML Configuration Examples

## Example 1: Basic GCC C Project

```yaml
project:
  name: simple-server
  language: [c]

compiler:
  compiler_path: gcc
  flags: ["-std=c11", "-Wall", "-Wextra", "-Wpedantic", "-g"]
  defines: ["_GNU_SOURCE", "DEBUG"]

source_groups:
  - name: main
    source_dirs: ["src/"]
    include_dirs: ["include/"]
    flags: []
    defines: []

dependencies:
  external_includes: []

build:
  output: "server"

  linker:
    flags: ["-lpthread", "-lm"]

  modes:
    debug:
      output_dir: "build/debug"
      output_name: "server_debug" # Debug binary with suffix
      source_groups: ["main"] # Mandatory: specify which groups to build
      extra_flags: []
      linker_flags: []

    release:
      output_dir: "build/release"
      source_groups: ["main"] # Must explicitly list groups
      extra_flags: ["-O3", "-DNDEBUG", "-flto"]
      linker_flags: ["-s"]
```

## Example 2: Clang with Sanitizers (C++)

```yaml
project:
  name: fast-parser
  language: [cpp]

compiler:
  compiler_path: clang++
  flags: ["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fcolor-diagnostics"]
  defines: ["_FORTIFY_SOURCE=2"]

source_groups:
  - name: core
    source_dirs: ["src/core/"]
    include_dirs: ["include/", "src/core/internal/"]
    flags: ["-ffast-math"]
    defines: []

  - name: tests
    source_dirs: ["tests/"]
    include_dirs: ["include/", "tests/lib/"]
    flags: ["-fno-omit-frame-pointer"]
    defines: ["TESTING", "VERBOSE_ERRORS"]

dependencies:
  external_includes: ["/usr/include/catch2"]

build:
  output: "parser"

  linker:
    flags: ["-lstdc++", "-lm"]

  modes:
    debug:
      output_dir: "build/debug"
      output_name: "parser_test" # Different name for debug with tests
      source_groups: ["core", "tests"] # Include tests in debug build
      extra_flags: ["-O0", "-g3", "-fsanitize=address", "-fsanitize=undefined"]
      linker_flags: ["-fsanitize=address", "-fsanitize=undefined"]

    release:
      output_dir: "build/release"
      source_groups: ["core"] # Exclude tests from release build
      extra_flags: ["-O3", "-DNDEBUG", "-march=native", "-flto"]
      linker_flags: ["-s", "-flto"]
```

## Example 3: ARM Cross-Compilation

```yaml
project:
  name: embedded-app
  language: [c]

compiler:
  compiler_path: arm-linux-gnueabihf-gcc
  flags: ["-std=c99", "-Wall", "-Wextra", "-march=armv7-a", "-mfpu=neon", "-mfloat-abi=hard"]
  defines: ["ARM_TARGET", "EMBEDDED"]

source_groups:
  - name: main
    source_dirs: ["src/"]
    include_dirs: ["include/", "platform/arm/"]
    flags: []
    defines: []

  - name: drivers
    source_dirs: ["drivers/"]
    include_dirs: ["include/", "drivers/include/"]
    flags: ["-fno-strict-aliasing"]
    defines: ["DRIVER_VERSION=2"]

dependencies:
  external_includes: ["/opt/arm-sdk/include"]

build:
  output: "embedded-app.elf"

  linker:
    flags: ["-lpthread", "-lrt"]

  modes:
    debug:
      output_dir: "build/arm-debug"
      output_name: "embedded-app-debug.elf"
      source_groups: ["main", "drivers"] # Both groups for debugging
      extra_flags: ["-O1", "-g3"]
      linker_flags: []

    release:
      output_dir: "build/arm-release"
      source_groups: ["main", "drivers"] # Same groups for production
      extra_flags: ["-O2", "-DNDEBUG", "-ffunction-sections", "-fdata-sections"]
      linker_flags: ["-Wl,--gc-sections", "-s"]
```

## Example 4: Windows MinGW Cross-Compilation

```yaml
project:
  name: win-tool
  language: [c]

compiler:
  compiler_path: x86_64-w64-mingw32-gcc
  flags: ["-std=c11", "-Wall", "-Wextra", "-municode"]
  defines: ["UNICODE", "_UNICODE", "WINVER=0x0601"]

source_groups:
  - name: main
    source_dirs: ["src/"]
    include_dirs: ["include/"]
    flags: []
    defines: []

  - name: win32
    source_dirs: ["src/platform/windows/"]
    include_dirs: ["include/", "src/platform/windows/"]
    flags: ["-mwindows"]
    defines: ["WIN32_LEAN_AND_MEAN"]

dependencies:
  external_includes: []

build:
  output: "tool.exe"

  linker:
    flags: ["-lws2_32", "-lkernel32", "-luser32"]

  modes:
    debug:
      output_dir: "build/win-debug"
      output_name: "tool_debug.exe"
      source_groups: ["main", "win32"] # Include all platform code
      extra_flags: ["-O0", "-g", "-gcodeview"]
      linker_flags: ["-Wl,--subsystem,console"]

    release:
      output_dir: "build/win-release"
      source_groups: ["main", "win32"] # Same groups for release
      extra_flags: ["-O3", "-DNDEBUG"]
      linker_flags: ["-s", "-Wl,--subsystem,windows"]
```

## Example 5: Multi-Library Project with External Dependencies

```yaml
project:
  name: http-server
  language: [c]

compiler:
  compiler_path: gcc
  flags: ["-std=c17", "-Wall", "-Wextra", "-Wshadow", "-Wformat=2", "-g"]
  defines: ["_POSIX_C_SOURCE=200809L", "_DEFAULT_SOURCE"]

source_groups:
  - name: server
    source_dirs: ["src/server/"]
    include_dirs: ["include/", "src/server/internal/"]
    flags: []
    defines: []

  - name: protocol
    source_dirs: ["src/protocol/"]
    include_dirs: ["include/", "src/protocol/"]
    flags: ["-Wno-unused-parameter"]
    defines: ["HTTP_VERSION=11"]

  - name: crypto
    source_dirs: ["src/crypto/"]
    include_dirs: ["include/"]
    flags: ["-fstack-protector-strong"]
    defines: ["USE_OPENSSL"]

  - name: tests
    source_dirs: ["tests/"]
    include_dirs: ["include/", "tests/"]
    flags: []
    defines: ["UNIT_TESTING"]

dependencies:
  external_includes:
    ["/usr/include/openssl", "/usr/local/include", "/opt/libevent/include"]

build:
  output: "httpd"

  linker:
    flags: ["-lpthread", "-lssl", "-lcrypto", "-levent", "-ldl"]

  modes:
    debug:
      output_dir: "build/debug"
      output_name: "httpd_debug"
      source_groups: ["server", "protocol", "crypto", "tests"] # Include tests
      extra_flags: ["-O0", "-DDEBUG_LOGGING"]
      linker_flags: []

    release:
      output_dir: "build/release"
      source_groups: ["server", "protocol", "crypto"] # No tests in production
      extra_flags: ["-O3", "-DNDEBUG", "-flto", "-fstack-protector-strong"]
      linker_flags: ["-s", "-flto", "-Wl,-z,relro,-z,now"]
```

## Example 6: RISC-V Bare Metal

```yaml
project:
  name: riscv-firmware
  language: [c]

compiler:
  compiler_path: riscv64-unknown-elf-gcc
  flags:
    [
      "-std=c11",
      "-Wall",
      "-Wextra",
      "-march=rv64imac",
      "-mabi=lp64",
      "-mcmodel=medany",
      "-fno-common",
      "-ffunction-sections",
      "-fdata-sections",
    ]
  defines: ["BARE_METAL", "RISCV64"]

source_groups:
  - name: boot
    source_dirs: ["src/boot/"]
    include_dirs: ["include/"]
    flags: ["-nostdlib", "-nostartfiles"]
    defines: ["BOOT_STAGE"]

  - name: kernel
    source_dirs: ["src/kernel/"]
    include_dirs: ["include/", "src/kernel/arch/riscv/"]
    flags: ["-ffreestanding"]
    defines: ["KERNEL_MODE"]

  - name: drivers
    source_dirs: ["src/drivers/"]
    include_dirs: ["include/", "src/drivers/"]
    flags: ["-ffreestanding"]
    defines: ["DRIVER_MODE"]

dependencies:
  external_includes: []

build:
  output: "firmware.elf"

  linker:
    flags: ["-nostdlib", "-nostartfiles", "-T", "linker.ld"]

  modes:
    debug:
      output_dir: "build/riscv-debug"
      source_groups: ["boot", "kernel", "drivers"] # All components
      extra_flags: ["-O1", "-g3"]
      linker_flags: []

    release:
      output_dir: "build/riscv-release"
      source_groups: ["boot", "kernel"] # Minimal firmware without drivers
      extra_flags: ["-Os", "-DNDEBUG"]
      linker_flags: ["-Wl,--gc-sections"]
```

## Example 7: Static and Shared Libraries

This config uses the older mode-based form: without `targets`, a mode that
lists `source_groups` describes one target, typed by `build.type` and named by
`build.output`. Example 8 shows the same library as a target.

```yaml
project:
  name: mylib
  language: [c]

compiler:
  compiler_path: gcc
  flags: ["-std=c17", "-Wall", "-Wextra"]
  defines: []

source_groups:
  - name: core
    source_dirs: ["src/"]
    include_dirs: ["include/"]

build:
  output: "libmylib.a"
  type: static

  modes:
    debug:
      output_dir: "build/debug"
      source_groups: ["core"]
      extra_flags: ["-g", "-O0"]

    release:
      output_dir: "build/release"
      source_groups: ["core"]
      extra_flags: ["-O2", "-DNDEBUG"]
```

```bash
c2 build --mode debug       # build/debug/libmylib.a
c2 build --mode release     # build/release/libmylib.a
c2 generate --mode release  # the release groups and extra_flags, for your editor
```

Cross-compiling a static library: set `AR` beside `CC`.

```bash
CC=aarch64-linux-gnu-gcc AR=aarch64-linux-gnu-ar c2 build --mode release
```

## Example 8: Several Targets, Linked Libraries and Copied Files

Targets say what to produce; modes say how to compile. Every mode builds
every target. `c2` adds no flags of its own: `-MMD`, `-fPIC` and `-shared`
come from this config.

```yaml
project:
  name: game
  language: [c]

compiler:
  compiler_path: gcc
  flags: ["-std=c23", "-Wall", "-Wextra", "-MMD"] # -MMD: rebuild when headers change

source_groups:
  - name: engine
    source_dirs: ["src/engine/"]
    include_dirs: ["include/"]
    flags: ["-fPIC"]             # engine is linked into the shared plugin
  - name: app
    source_dirs: ["src/app/"]
    include_dirs: ["include/"]
  - name: plugin
    source_dirs: ["src/plugin/"]
    include_dirs: ["include/"]
    flags: ["-fPIC"]
  - name: tests
    source_dirs: ["tests/"]
    include_dirs: ["include/", "tests/"]
    defines: ["UNIT_TESTING"]

targets:
  - name: engine
    type: static                 # libengine.a
    source_groups: [engine]

  - name: game                   # executable by default
    source_groups: [app]
    link_targets: [engine]
    linker_flags: ["-lm"]
    files:
      - from: assets/            # build/<mode>/assets/
      - from: config/default.toml
        to: config.toml          # build/<mode>/config.toml

  - name: plugin
    type: dynamic                # named libplugin.so; linkable by other targets
    source_groups: [plugin]
    link_targets: [engine]
    linker_flags: ["-shared"]

  - name: tests
    source_groups: [tests]
    link_targets: [engine]

build:
  exclude_patterns: ["build/"]
  linker:
    flags: ["-pthread"]
  modes:
    debug:
      output_dir: build/debug
      extra_flags: ["-O0", "-g", "-fsanitize=address"]
      linker_flags: ["-fsanitize=address"]
    release:
      output_dir: build/release
      extra_flags: ["-O2", "-DNDEBUG"]
```

```bash
c2 build -m debug                  # all four targets
c2 build -m release -t game        # game and engine only
c2 build -m debug -t tests -j 4    # tests and engine, four compiles at once
c2 generate -t tests               # editor sees tests and engine
```

## Key Points

### Targets and Modes

- A target is what to produce: `executable`, `static` or `dynamic`.
- A mode is how to compile: `extra_flags`, `linker_flags`, `output_dir`.
- Mode names are free: `debug`, `unit_tests`, `windows_release`, `minimal`.
- `-t <name>` builds or shows one target plus the libraries it links.
- Without `--mode`, the base flags and `build.output_dir` apply.
- In older configs without `targets`, a mode's `source_groups` describe one
  target; with `targets`, modes hold flags only.

### Unknown Keys Are Errors

A misspelled key, such as `source_dir` for `source_dirs`, stops `c2` with the
line and column instead of being ignored.

### Lists May Be Omitted

An omitted list (`flags`, `defines`, `include_dirs`, ...) is empty, so
`flags: []` and leaving `flags` out mean the same thing.

### Excluding Paths

`build.exclude_patterns` removes files found below a source directory:

- `name/` skips any directory called `name`
- `*suffix` skips files whose name ends with `suffix`, such as `*_generated.c`
- anything else skips a path component or a whole path equal to it

Patterns apply below each source directory, so listing a directory in
`source_dirs` always includes it.

### Compiler Selection

- `gcc` - Standard GNU Compiler
- `g++` - GNU C++ Compiler
- `clang` / `clang++` - LLVM compiler with better diagnostics
- `arm-linux-gnueabihf-gcc` - ARM hard-float cross-compiler
- `x86_64-w64-mingw32-gcc` - Windows cross-compiler (MinGW)
- `riscv64-unknown-elf-gcc` - RISC-V bare metal

### Common Flag Patterns

**Debug builds:**

- `-O0` - No optimization
- `-g3` - Full debug info
- `-fsanitize=address` - Memory error detection
- `-fsanitize=undefined` - Undefined behavior detection

**Release builds:**

- `-O3` - Maximum optimization
- `-DNDEBUG` - Disable assertions
- `-flto` - Link-time optimization
- `-march=native` - CPU-specific optimizations

**Embedded/Bare metal:**

- `-Os` - Optimize for size
- `-ffunction-sections` - Separate functions
- `-fdata-sections` - Separate data
- `-nostdlib` - Don't link standard library
- `-ffreestanding` - Freestanding environment

**Security hardening:**

- `-fstack-protector-strong` - Stack canaries
- `-D_FORTIFY_SOURCE=2` - Buffer overflow detection

### Extensions and Standards

`project.language` lists the source extensions to compile, without the dot: `[c]`, `[cpp]`, or `[cpp, c]` for a C++ project with some C files. One compiler compiles every file, so a mixed project needs a C++ compiler, and its C files must also be valid C++.

The standard is a compiler flag like any other, so it goes in `compiler.flags`:

- C: `-std=c89`, `-std=c99`, `-std=c11`, `-std=c17`, `-std=c23`
- C++: `-std=c++11`, `-std=c++14`, `-std=c++17`, `-std=c++20`, `-std=c++23`

## Usage Tips

1. **Start simple** - Begin with Example 1 and add complexity as needed
2. **One target per editor view** - `c2 generate -t tests` shows your editor just the tests and what they link
3. **Use verbose mode** - `--verbose` shows the compiler, flags and every file
4. **Keep it current** - `c2 watch` rewrites the file when sources or the config change
5. **Cross-compilation** - Set the compiler in YAML or with the `CC` environment variable

## Common Target Patterns

### Tests Beside the App

```yaml
targets:
  - name: core
    type: static
    source_groups: [core]
  - name: app
    source_groups: [main]
    link_targets: [core]
  - name: tests
    source_groups: [tests, benchmarks]
    link_targets: [core]
```

### Platform-Specific Targets

```yaml
targets:
  - name: app-linux
    source_groups: [core, platform_linux]
  - name: app-windows
    output: app.exe
    source_groups: [core, platform_windows]
```

Build one with `c2 build -t app-linux`.

### Minimal vs Full

```yaml
targets:
  - name: app-lite
    source_groups: [core]
  - name: app-full
    source_groups: [core, extras, plugins]
```
