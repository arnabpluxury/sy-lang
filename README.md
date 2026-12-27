# Sy-Lang

Lightweight programming language, compiler, and CLI toolchain (`sy_cli.py`) for web development workflows, with prebuilt Windows `.msi` installers.

## Features

- **Compiler & CLI (`sy_cli.py`)**: Compiles `.sy` source files into web-ready output with minimal boilerplate.
- **Windows Distribution**: Ships prebuilt `.msi` packages via GitHub Releases for `PATH` integration.
- **Agent-Friendly Layout**: Includes repository conventions in `AGENTS.md` and contribution guidelines in `CONTRIBUTING.md`.

## Installation

### Windows (Installer)

1. Download the latest `.msi` installer from [Releases](../../releases).
2. Run the installer and open a new terminal to verify `sy` is on `PATH`.

### From Source

```bash
git clone [https://github.com/](https://github.com/)<your-username>/<your-repo>.git
cd <your-repo>
python sy_cli.py --help
```

## Usage

```bash
python sy_cli.py --help
```

Replace the subcommand above with the build/check flags implemented in `sy_cli.py`.

## Project Layout

```text
.
├── sy_cli.py          # CLI entrypoint and compiler driver
├── AGENTS.md          # Guidelines for coding agents
├── CONTRIBUTING.md    # Issue and PR workflow
├── LICENSE            # MIT License
└── README.md
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for bug reports, branch naming, and pull request expectations.

## License

[MIT License](LICENSE) — Copyright (c) 2026 Arnab Barua (Synerix Studio).
