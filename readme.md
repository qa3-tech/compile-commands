# c2: Compile Commands and Builds

`c2` reads one `project.yaml` and:

- writes `compile_commands.json`, so clangd-based editors (Neovim, Zed, VS Code, Helix and others) resolve symbols, includes and flags
- builds your executables and libraries, recompiling only what changed, and copies the files each one needs


## The Problem

Editors need `compile_commands.json` for C and C++ language support, and projects need building. The usual answer is CMake, Meson or Bazel. For most projects, that is massive overkill.

## The Solution

Describe your project once in `project.yaml`, then:

- `c2 generate` writes `compile_commands.json`
- `c2 watch` keeps it current while you add files or edit the config
- `c2 build` compiles, links, archives and copies what changed

## Installation

Needs a Rust toolchain (edition 2024).

```bash
git clone https://github.com/qa3-tech/compile-commands.git
cd compile-commands
cargo install --path .
```

## Quick Start

**1. Create `project.yaml`:**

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
  - name: app
    source_dirs: ["src/app/"]
    include_dirs: ["include/"]
  - name: tests
    source_dirs: ["tests/"]
    include_dirs: ["include/"]

targets:
  - name: engine
    type: static
    source_groups: [engine]

  - name: game
    source_groups: [app]
    link_targets: [engine]
    linker_flags: ["-lm"]
    files:
      - from: assets/
      - from: config/default.toml
        to: config.toml

  - name: tests
    source_groups: [tests]
    link_targets: [engine]

build:
  exclude_patterns: ["build/"]
  modes:
    debug:
      output_dir: build/debug
      extra_flags: ["-O0", "-g"]
    release:
      output_dir: build/release
      extra_flags: ["-O2", "-DNDEBUG"]
```

**2. Point your editor at the code:**

```bash
c2 generate        # or: c2 watch
```

**3. Build:**

```bash
c2 build -m debug               # engine, game and tests in build/debug
c2 build -m release -t game     # game and the engine it links
```

See `EXAMPLES.md` for more configurations (Clang, ARM, MinGW, RISC-V and others).

## Commands

```
c2 generate [options]              Write compile_commands.json once
c2 watch [options] [-i <seconds>]  Rewrite it whenever the result changes
c2 build [options] [-j <jobs>]     Compile, link and copy what changed
c2 --help | --version

Options:
  -c, --config <file>     Config file (default: project.yaml)
  -o, --output <file>     generate and watch: output file (default: compile_commands.json)
  -m, --mode <name>       Use a build mode's flags and output folder
  -t, --target <name>     Only this target and the libraries it links; repeatable
  -v, --verbose           Show the compiler, flags, files and commands
  -i, --interval <secs>   watch only: seconds between checks, 1 to 3600 (default: 2)
  -j, --jobs <count>      build only: compiles at once, 1 to 256 (default: CPU count)
```

## Targets and Modes

A **target** is what to produce: an executable, a static library or a shared library. A **mode** is how to compile: extra flags, extra linker flags and an output folder. Every mode builds every target, so two binaries in debug and release need two targets and two modes, not four modes.

| Target key     | Meaning |
| -------------- | ------- |
| `name`         | Letters, digits, `-`, `_` or `.` |
| `type`         | `executable` (default), `static` or `dynamic` |
| `output`       | File name in the output folder; defaults to `name`, `libname.a`, or `libname.so` (`.dylib` on macOS, `name.dll` and `name.exe` on Windows) |
| `source_groups`| Groups compiled into the target |
| `link_targets` | Library targets to link; their libraries link too |
| `linker_flags` | Flags for this target's link, after the shared ones |
| `files`        | Files or folders copied into the output folder: `from`, and optionally `to` |

| Mode key       | Meaning |
| -------------- | ------- |
| `output_dir`   | Output folder (default: `build.output_dir`, else `build`) |
| `extra_flags`  | Added to `compiler.flags` |
| `linker_flags` | Added to `build.linker.flags` |

Without `--mode`, `c2` uses the base flags and `build.output_dir`.

## How `build` Works

- **Objects** go to `<output_dir>/obj/<group>/<source>.o`. A group shared by several targets compiles once.
- **Recompiles only what changed.** An object rebuilds when its source or its compile command changed; the command is stored beside the object, so changing a flag rebuilds, which make does not do. To rebuild when a header changes too, add `-MMD` to your flags: the compiler then writes `<object minus .o>.d`, and `c2` reads it.
- **Compiles in parallel** on every CPU, or `-j <count>`. Each file's compiler output prints as one block.
- **Links in order:** each library before the targets that link it. An executable or shared library links its objects, then every library it reaches through `link_targets`, in the order a linker needs.
- **Static libraries** are archived with `ar rcs` (or `$AR`), rebuilt from scratch so removed files leave the archive.
- **Shared libraries** need the flags your compiler wants, such as `-shared` in the target's `linker_flags` and `-fPIC` in the flags of every group that ends up in one. `type: dynamic` only sets the default file name and lets other targets link it.
- **Files** copy when the destination is missing, older or a different size. Copies stay inside the output folder.

A build that finds nothing to do prints `Up to date: <output_dir>`. A failed compile or link stops the build with exit code 1.

### Flags Come from Your Config

`c2` runs only the flags `project.yaml` (or the environment) gives it. The rest is the minimum to run each step:

- `-I<dir>` and `-D<define>`, written from `include_dirs`, `external_includes` and `defines`
- `-c -o <object> <source>` to compile, and `-o <output>` to link
- `ar rcs <library> <objects>` to archive a static library

`compiler_path` (or `CC`) picks the program, and the language standard is a flag like any other (`-std=c23`). Any compiler that takes those few flags works: GCC, Clang, their cross-compilers, and MinGW or Clang on Windows. MSVC's `cl.exe` uses `/c`, `/Fo`, `/I` and `/D`, and links with `link.exe` and `lib.exe`, so it is not supported.

## Using c2 Beside Make

`c2 build` covers sources, objects, executables, libraries and copied files. It runs no custom steps: code generators, asset pipelines, tests, installs or packaging. Make, tusk or CMake still fit there, in two ways:

- **Make builds, `c2` feeds the editor.** Projects that already build several programs with make can keep their Makefile and use `c2 generate` or `c2 watch` only for `compile_commands.json`. `c2` never needs to build to be useful.
- **Make orchestrates, `c2` compiles.** A Makefile or `tusk.yml` runs code generation, then `c2 build -m release`, then tests or packaging.

## Output of `generate`

Each entry lists its arguments as an array, so paths and defines with spaces need no quoting:

```json
[
  {
    "directory": "/home/you/game",
    "arguments": ["gcc", "-std=c23", "-Wall", "-Wextra", "-MMD", "-Iinclude/",
                  "-c", "-o", "build/obj/app/src/app/main.c.o", "src/app/main.c"],
    "file": "src/app/main.c",
    "output": "build/obj/app/src/app/main.c.o"
  }
]
```

Arguments come in this order: compiler, compile flags, defines, the group's flags, include directories (group, then `external_includes`), the group's defines, then `-c -o <object> <file>`. They are exactly what `build` runs.

Without `--target`, every source group is listed. With `--target`, only that target's groups and those of the libraries it links. Entries are sorted by file; a file that two listed groups both find keeps the first group's flags, with a warning.

`generate` leaves the file untouched when its content would not change. Both `generate` and `watch` write through a temporary file and a rename, so an editor never reads a half-written file.

`watch` rebuilds the result every interval and writes only when it differs: a new or removed source file, or a config change. A broken config prints its error once, with the line and column, and watching continues until you fix it.

## Configuration Reference

Unknown keys are errors, so a typo such as `source_dir` stops `c2` with its line and column. Omitted lists are empty.

```yaml
project:
  name: my-project
  language: [c] # required: source extensions, without the dot

compiler:
  compiler_path: gcc # required
  flags: ["-std=c23", "-Wall", "-Wextra", "-g"] # every flag, standard included
  defines: ["_GNU_SOURCE", "DEBUG"]

source_groups:
  - name: main
    source_dirs: ["src/"]      # searched recursively
    include_dirs: ["include/"]
    flags: []
    defines: []

dependencies:
  external_includes: ["vendor/include"] # added to every file

targets: [] # see Targets and Modes

build:
  output_dir: build
  exclude_patterns: ["build/", "*_generated.c"]
  linker:
    flags: ["-pthread"]        # every link
  modes: {}                    # see Targets and Modes
```

`language` lists the extensions to compile: `[c]` compiles `.c` files, `[cpp, c]` compiles both. One compiler and one set of flags compile every file:

- A C++ project with `g++` or `clang++` compiles its `.c` files as C++. C that is also valid C++ builds; C-only code (a variable named `class`, `malloc` without a cast) fails to compile.
- A C project with `gcc` compiles a `.cpp` file as C++ (with a warning about a C `-std`), then fails to link, since `gcc` does not link the C++ library.

C files compiled as C++ get C++ symbol names, so an `extern "C"` declaration of them fails to link. To compile them as C, give them their own group and pass the language and standard as group flags:

```yaml
compiler:
  compiler_path: g++
  flags: ["-Wall"]
source_groups:
  - name: main
    source_dirs: ["src/"]
    flags: ["-std=c++20"]
  - name: c_code
    source_dirs: ["csrc/"]
    flags: ["-x", "c", "-std=c17"]
```

`exclude_patterns`, applied below each source directory:

- `name/` skips any directory called `name`
- `*suffix` skips files whose name ends with `suffix`
- anything else skips a path component or a whole path equal to it

### Configs Without Targets

Configs written for the earlier build script keep working. Without `targets`, a mode that lists `source_groups` describes one target: named after `project.name`, typed by the mode's `type` or `build.type`, and saved as the mode's `output_name`, else `build.output`. A config with `targets` cannot also list `source_groups` in a mode.

## Environment Variables

Set variables replace the matching config values, even when set to an empty string:

| YAML config                                   | Environment variable  |
| --------------------------------------------- | --------------------- |
| `compiler.compiler_path`                         | `CC`       |
| `compiler.flags` and a mode's `extra_flags`      | `CFLAGS`   |
| `compiler.defines`                               | `CPPFLAGS` |
| `build.linker.flags` and a mode's `linker_flags` | `LDFLAGS`  |
| the archiver, `ar`                               | `AR`       |

`c2` reads `CC` and `CFLAGS` for C and C++ projects alike, since one compiler compiles every file.

A target's own `linker_flags` always apply. Flag variables are split like a shell would split them, so `CFLAGS='-DNAME="two words"'` stays one argument.

## Cross-Compilation

```bash
CC=arm-linux-gnueabihf-gcc AR=arm-linux-gnueabihf-ar c2 build -m release
CC=x86_64-w64-mingw32-gcc c2 build -m release
CC=riscv64-unknown-elf-gcc c2 generate
```

Or set the compiler in YAML:

```yaml
compiler:
  compiler_path: "arm-linux-gnueabihf-gcc"
  flags: ["-march=armv7-a", "-mfpu=neon"]
```

## Changes from the Python Scripts

- One binary, `c2`, replaces the three scripts; no Python or `pyyaml` needed.
- `targets` describe several artifacts, with libraries linked between them and files copied beside them; modes hold flags only.
- Modes take any name.
- `build` recompiles only what changed (sources, headers, commands) and compiles in parallel; the scripts recompiled everything, one file at a time.
- Object paths keep the group and source path, so `src/a/util.c` and `src/b/util.c` no longer share `util.o`.
- `generate` writes an `arguments` array instead of one `command` string, and `--mode` and `--target` apply to it.
- `exclude_patterns` now takes effect; the scripts read it but never used it.
- Unknown config keys, modes, groups and targets, link cycles and unterminated quotes in flag variables are errors.
- A project with no source files exits 1 instead of printing a warning and exiting 0.
- `watch` follows config changes and writes only when the result changes.
- `project.language` lists source extensions (`[c]`, `[cpp, c]`), and `compiler.compiler_path` is required.
- `project.standard` is gone; put `-std=...` in `compiler.flags`. Old configs fail with a hint that shows the fix.
- `CXX` and `CXXFLAGS` are no longer read; `CC` and `CFLAGS` apply to every project.
- There is no `--clean`; delete the output folder instead. The old one removed every file without an extension in it.

## Development

```bash
cargo test      # tests/c2/main.rs runs one suite per file; the real-build suite needs gcc
cargo clippy --all-targets
```

```
src/main.rs         calls cli::run
src/cli.rs          parses arguments, dispatches to a subcommand
src/commands/       generate.rs, watch.rs, build.rs: one file per subcommand
src/project.rs      effects the subcommands share: config, discovery, writing
src/core/           pure: config, plan, targets, flags, discovery, entries,
                    build_plan, depfile, watch_state
```

`core` holds every decision and touches no files, processes or environment. `commands` and `project` read, run tools and write.

## Philosophy

Not every C project needs a build system generator. Describe the sources, the flags, the includes and the artifacts once, and let both the editor and the build read the same description.
