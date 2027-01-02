# Development environment and tasks for roc-gui, realised by roc-blueprint.
#
#     blueprint run check                  # pins, policy, bindings, scripts and applications
#     blueprint run build                  # the host and every application
#     blueprint run test                   # every application's specifications
#     blueprint run test -- examples/todos # one application's
#     blueprint run example todos          # an example, again after each change
#     blueprint run test-rust              # the tests of the host's crates
#     blueprint run lint                   # rustfmt and Clippy
#     blueprint run observe -- query FILE  # record, query and compare captures
#     CHROME=PATH blueprint run web        # examples as web pages, checked in Chromium
#     blueprint run docs                   # HTML, PDF, Markdown and compiler API reference
#     blueprint run gallery                # the films of the examples that the README shows
#     blueprint shell                      # the development environment
#     blueprint update                     # refresh Blueprint.lock
#
# `roc-stable` runs the scripts under scripts/, and tasks name it because
# Windows reads no `#!` line. Bare `roc` is the latest
# numbered Roc release, which the machine provides: the platform, its
# applications and its benchmarks name no compiler.
app [config] { pf: platform "https://github.com/lukewilliamboswell/roc-blueprint/releases/download/0.16.0/AaHvGQD7YiPWwCoFP2yodtMvyXCX7paXPngb6gCFCtG3.tar.zst" }

import pf.Config
import pf.Recipes
import pf.System

# Every script's `roc` header field names this release.
tooling = { compiler: "0.1.0" }

# What `roc-policy check` enforces. The rules that name no value of this file
# are in the profile, which it reads only at the digest recorded here.
repository_policy = {
	schema_version: 2,
	roots: ["platform", "examples", "benchmarks", "cli", "observatory", "glue", "scripts"],
	profiles: [{ name: "repository", path: "scripts/repository-policy.roc.txt", definition: "profile", sha256: "9c59213329688658adeaabea98c11e20211f8890c4fff50d094ba032a0269e83" }],
	rules: [{ id: "tooling/pin", kind: CompilerPin, include: ["scripts/**/*.roc"], value: tooling.compiler }],
	overrides: [],
}

# Cargo.lock names this version of wasm-bindgen, and the tool must match it.
wasm_bindgen : System -> Config.Download
wasm_bindgen = |system| {
	triple = match system {
		"x86_64-linux" => "x86_64-unknown-linux-musl"
		"aarch64-darwin" => "aarch64-apple-darwin"
		_ => return Unavailable
	}
	folder = "wasm-bindgen-0.2.130-${triple}"
	Archive("https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/${folder}.tar.gz", TarGz, "${folder}/wasm-bindgen")
}

config = [
	Name("roc-gui"),
	Systems(["x86_64-linux", "aarch64-darwin", "x86_64-windows"]),
	# The revision dependencies/nixpkgs-pin.nix gives the linker inputs.
	Packages("nix", From(NixPackages("github:NixOS/nixpkgs/6774f7bc253789b113a4f39285dc0fa100abeacc"))),
	Environment("policy", [Programs([Fetch("roc-policy", Recipes.file("https://github.com/lukewilliamboswell/roc-automation/releases/download/tools-0.15.0/roc-policy-{system}"))])]),
	Environment(
		"scripts",
		[
			Extend("policy"),
			Programs([Fetch("roc-stable", Recipes.roc_release(tooling.compiler))]),
			# `roc-stable deps scripts/check_all.roc` lists these.
			RocPackages([
				"https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
				"https://github.com/roc-lang/http/releases/download/1.0.0/6ZUwqYhCS8PU9Mo6MF7oV82ET2o7KYb57CLKDq4cq4sS.tar.zst",
			]),
			Expect(["roc", "git", "python3"]),
		],
	),
	Environment("docs", [Programs([Fetch("roc-docs", Recipes.file("https://github.com/lukewilliamboswell/roc-automation/releases/download/tools-0.15.0/roc-docs-{system}"))]), Expect(["sh"])]),
	Environment("release", [Extend("scripts"), Programs([Fetch("release-package", Recipes.file("https://github.com/lukewilliamboswell/roc-automation/releases/download/tools-0.15.0/release-package-{system}"))])]),
	# rustup installs the toolchain that rust-toolchain.toml names. The rest is
	# what GPUI builds against and presents through on Linux; Xcode has it all
	# on macOS, and Windows needs rustup and Zig on PATH.
	Environment(
		"dev",
		[
			Extend("scripts"),
			ToolsFor("x86_64-linux", ["nix#rustup", "nix#clang", "nix#pkg-config", "nix#fontconfig", "nix#libxkbcommon", "nix#wayland", "nix#vulkan-loader", "nix#sway"]),
			ToolsFor("aarch64-darwin", ["nix#rustup"]),
		],
	),
	# The checks drive the Chromium that CHROME names.
	Environment(
		"web",
		[
			Extend("scripts"),
			Programs([Fetch("wasm-bindgen", wasm_bindgen)]),
			ToolsFor("x86_64-linux", ["nix#rustup", "nix#clang", "nix#nodejs", "nix#binaryen"]),
			ToolsFor("aarch64-darwin", ["nix#rustup", "nix#nodejs", "nix#binaryen"]),
		],
	),
	Shell("default", [Use("dev")]),
	Task("check", [Use("scripts"), Run(["roc-stable", "scripts/check_all.roc"])]),
	Task("policy", [Use("policy"), Run(["roc-policy"])]),
	Task("lint", [Use("dev"), Run(["roc-stable", "scripts/lint.roc"])]),
	Task("build", [Use("dev"), Run(["roc-stable", "scripts/build.roc"])]),
	Task("test", [Use("scripts"), Run(["roc-stable", "scripts/test_apps.roc"])]),
	Task("example", [Use("scripts"), Run(["roc-stable", "scripts/example.roc"])]),
	Task("test-rust", [Use("dev"), Run(["python3", "scripts/run_cargo.py", "test", "--locked", "--workspace", "--exclude", "roc-gui-web", "--exclude", "roc-gui-web-app"])]),
	Task("observe", [Use("scripts"), Run(["roc", "cli/main.roc", "observe"])]),
	Task("web", [Use("web"), Run(["roc-stable", "scripts/web.roc"])]),
	# What a release's web pages are made of, sealed and checked like a native host.
	Task("web-host", [Use("web"), Run(["python3", "scripts/prepare_host_build.py", "--web"])]),
	Task("web-candidate", [Use("web"), Run(["python3", "scripts/prepare_gui_host_release.py", "--target", "wasm32"])]),
	Task("docs", [Use("docs"), Run(["roc-docs", "build", "--workspace", ".", "--pdf-filename", "roc-gui.pdf", "--site-url", "https://lukewilliamboswell.github.io/roc-gui/", "--api-entrypoint", "platform/main.roc"])]),
	Task("gallery", [Use("scripts"), Run(["roc-stable", "scripts/gallery.roc"])]),
	Task("docs-path", [Use("docs"), Run(["sh", "-c", "realpath \"$(command -v roc-docs)\""])]),
	Task("link-inputs", [Use("scripts"), Run(["roc-stable", "scripts/link_inputs.roc"])]),
	Task("release-version", [Use("scripts"), Run(["roc-stable", "scripts/release_version.roc"])]),
	Task("release-build", [Use("release"), Run(["roc-stable", "scripts/release.roc"])]),
	Task("release-package", [Use("release"), Run(["release-package"])]),
]
