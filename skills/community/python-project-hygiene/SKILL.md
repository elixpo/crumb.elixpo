---
name: python-project-hygiene
description: Set up or maintain a modern Python project with pyproject.toml, uv or pip-tools, ruff, mypy or pyright, and pytest. Use when starting a Python package or adding linting, typing, or tests. Do not use for application feature work, one-off scripts with no project metadata, or migrating an established toolchain unless the user asks for that migration.
license: MIT
---

# Python project hygiene

Prefer the toolchain the repository already uses. Detect it before suggesting
changes, and do not migrate tools unasked.

## 1. Detect the existing toolchain

Inspect the project root and the relevant package directory before editing:

- Metadata and build backend: `pyproject.toml`, `setup.py`, `setup.cfg`,
  `requirements*.txt`, `Pipfile`, or `poetry.lock`.
- Environment and dependency manager: `uv.lock`, `requirements.in` plus a
  compiled requirements file, `pdm.lock`, or `poetry.lock`.
- Lint and format configuration: `[tool.ruff]`, `ruff.toml`, `.ruff.toml`,
  `[tool.black]`, `[tool.isort]`, or a pre-commit configuration.
- Type checker: `[tool.mypy]`, `mypy.ini`, `[tool.pyright]`, or
  `pyrightconfig.json`.
- Tests: `[tool.pytest.ini_options]`, `pytest.ini`, `tox.ini`, `noxfile.py`,
  and the existing test layout.
- Automation: `Makefile`, `justfile`, `tox.ini`, `noxfile.py`, CI workflows,
  and documented contributor commands.

Report what is already established. If two tools overlap, preserve the one CI
actually runs and ask before removing or replacing the other. For a new project
with no established choices, prefer `pyproject.toml`, uv, ruff, one type
checker (mypy or pyright), and pytest. Do not add both type checkers by
default.

## 2. Keep project metadata in `pyproject.toml`

For a package, declare the build system, project metadata, runtime
dependencies, optional dependencies, and supported Python versions in
`pyproject.toml`. Keep development tools in the dependency group or extra the
project already uses. Pin or lock according to the existing manager:

- uv projects commit `uv.lock` and use `uv sync` / `uv run`.
- pip-tools projects edit the `.in` source files, regenerate the compiled
  `.txt` files, and commit both.
- Poetry or PDM projects keep their existing lockfile and commands.

Do not hand-edit a generated lockfile. Do not introduce a second dependency
manager beside the existing one.

## 3. Choose the layout deliberately

Use src-layout for a distributable package when starting fresh:

```text
pyproject.toml
src/<package_name>/__init__.py
tests/test_<feature>.py
```

Src-layout prevents tests from importing the package accidentally from the
repository root instead of the installed distribution. Configure the build
backend's package discovery for `src/` rather than adding path hacks.

Use flat layout when the repository already uses it, or for a small application
that is not distributed as a package:

```text
pyproject.toml
<package_name>/__init__.py
tests/test_<feature>.py
```

Do not move an existing package between layouts as part of routine hygiene.
That is a migration and needs the user's explicit request.

## 4. Configure checks narrowly

- Ruff: enable the rule sets the project already uses. For a new project,
  start with `E`, `F`, and `I`; add more only with a reason. Use ruff's
  formatter only if the project has chosen it or has no formatter yet.
- Mypy or pyright: set the Python version from project metadata, include the
  package and tests deliberately, and tighten strictness incrementally.
  Record unavoidable third-party gaps with targeted ignores, not blanket
  suppression.
- Pytest: set `testpaths` when discovery is ambiguous. Keep tests outside the
  shipped package unless the project already ships them intentionally.

Avoid changing formatting across unrelated files. A hygiene change should not
turn into a repository-wide rewrite unless the user asked for one.

## 5. Run the exact commands

Use the project's documented commands when they exist. Otherwise, for a uv
project, run:

```bash
uv sync
uv run ruff check .
uv run ruff format --check .
uv run mypy <package_path> tests
uv run pytest
```

Derive `<package_path>` from the layout in section 3: `src` for a src-layout
project, or the package directory itself (for example `mypackage`) in a flat
layout with no `src/`. Replace the mypy line with `uv run pyright` when
pyright is the chosen type checker. Omit the format check when the project
does not use ruff's formatter.

For a pip-tools project with an activated virtual environment, run:

```bash
python -m pip install -r requirements-dev.txt
ruff check .
ruff format --check .
mypy <package_path> tests
pytest
```

Use the same derived `<package_path>` as above (`src`, or the package
directory in a flat layout), and use `pyright` instead
of `mypy` when that is the established checker. If a command fails because a
tool is not installed, fix the development dependency declaration rather than
installing an unrecorded global tool.

## 6. Finish with evidence

Summarize the detected toolchain, files changed, and the exact lint,
type-check, and test commands run with their results. Call out any check that
could not run and why. If the work exposes a failing test unrelated to the
hygiene change, report it separately instead of weakening the test or the
configuration to make the run green.

For repairing an existing failing test suite, use the core `test-repair`
skill. For a requested toolchain migration, plan it as its own change and use
`safe-refactor` where relevant.
