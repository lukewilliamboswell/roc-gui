#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Stderr

Component : { kind : Str, copyright : Str, attribution : Str, package_url : Str, source_refs : List({ type : Str, url : Str }), id : Str, name : Str, producer : Str, version : Str, identity : Str, download : Str, sha256 : Str, license : Str, license_url : Str, modified : Str, target : Str, origin : Str }

Edge : { from : Str, to : Str, relation : Str, scope : Str, basis : Str }

Coverage : { scope : Str, component : Str, aspect : Str, status : Str, reason : Str, contact : Str }

Fragment : { components : List(Component), relationships : List(Edge), coverage : List(Coverage) }

Policy : { profile : Str, components : List(Component), relationships : List(Edge), coverage : List(Coverage), inputs : List({ input : Str, component : Str, reason : Str }), imported_documents : List(Str), unavailable_sboms : List(Str) }

Native : { bundle : Fragment, page : Fragment, sources : List({ filename : Str, components : List(Component), relationships : List(Edge), coverage : List(Coverage) }) }

## Prepare per-deliverable compositions. Shared Blueprint tooling generates and
## independently checks the standard documents against each final file's bytes.
main! = |raw_args| {
	(version, directory, hosts, cache, output) = match raw_args.map(OsStr.display) {
		[a, b, c, d, e] => (a, b, c, d, e)
		_ => return fail!("usage: scripts/sbom_composition.roc VERSION RELEASE HOSTS CACHE OUTPUT")
	}
	policy : Policy
	policy = Json.parse(Path.read_utf8!("sbom/composition.json")?) ?? return fail!("invalid reviewed SBOM policy")
	Path.create_all!(Path.utf8(output))?
	names = Path.list!(Path.utf8(directory))?.map_try(|entry| Path.filename(entry).map_ok(Path.display))?
	files = names.keep_if(|name| name.ends_with(".tar.zst") or name.ends_with(".tar") or name.ends_with(".zip") or name.ends_with(".tar.gz") or name.ends_with(".pdf") or name == "release-manifest.json")
	var $native = empty_native
	if files.any(|name| name.ends_with(".tar.zst") or name.starts_with("gui-host-sources-")) {
		native_path = "${output}/native-inputs.json"
		Cmd.new("python3").args(["scripts/native_inventory.py", OsStr.from_str(directory), OsStr.from_str(hosts), OsStr.from_str(cache), OsStr.from_str(native_path)]).call!()?
		$native = Json.parse(Path.read_utf8!(Path.utf8(native_path))?) ?? return fail!("invalid native build inventory")
	}
	commit = Cmd.new("git").args(["rev-parse", "HEAD"]).capture!()?.trim()
	own = component("roc-gui", "roc-gui", version, "https://github.com/lukewilliamboswell/roc-gui/tree/${commit}", "UPL-1.0")
	compiler_version = Cmd.new("roc").arg("version").capture!()?.trim().drop_prefix("Roc compiler version ")
	compiler = component("roc-compiler", "Roc compiler", compiler_version, "https://github.com/roc-lang/roc/releases/tag/${compiler_version}", "UPL-1.0")
	renderer = component("roc-docs", "roc-docs renderer", "tools-0.15.0", "https://github.com/lukewilliamboswell/roc-automation/releases/tag/tools-0.15.0", "UPL-1.0")
	for filename in files {
		var $fragment = empty_fragment
		if filename.ends_with(".tar.zst") {
			# The platform's header names these, and Roc fetches them for an
			# application that uses it.
			fetched = [
				component("roc-signals-engine", "roc-signals engine package", "0.12.0-rc1", "https://github.com/lukewilliamboswell/roc-signals/releases/tag/0.12.0-rc1", "UPL-1.0"),
				component("roc-time", "roc-time", "0.6.1", "https://github.com/lukewilliamboswell/roc-time/releases/tag/0.6.1", "UPL-1.0"),
			]
			$fragment = { ..$native.bundle, components: $native.bundle.components.concat(fetched), relationships: $native.bundle.relationships.concat(fetched.map(|found| edge("Subject", found.id, "dependsOn", "runtime", "The platform header names this package by its content hash"))) }
		} else if filename.starts_with("gui-host-sources-") {
			selected = $native.sources.find_first(|source| source.filename == filename) ?? return fail!("source companion has no native inventory")
			$fragment = { components: selected.components, relationships: selected.relationships, coverage: selected.coverage }
		} else if filename.starts_with("roc-gui-web-") {
			$fragment = $native.page
		} else if filename.ends_with(".pdf") {
			font_source = "https://github.com/lukewilliamboswell/roc-font/releases/download/0.2.2/ANMZU7M32nj7s2pKZnbjHpzsJjJSMFNoYMdEFa6KYo8Z.tar.zst"
			fonts = ["Inter", "Merriweather", "FiraCode"].map(|name| component("font-${name}", name, "roc-font-0.2.2", "${font_source}#fonts/${name}", "OFL-1.1"))
			$fragment = { components: fonts.concat([renderer, component("roc-docs-theme", "roc-docs shared theme", "5972e4b0211283afbe4dc159477dc81e0975ac76", "https://github.com/lukewilliamboswell/roc-automation/tree/5972e4b0211283afbe4dc159477dc81e0975ac76/tools/roc-docs", "UPL-1.0")]), relationships: fonts.map(|font| edge("Subject", font.id, "contains", "", "Licensed font data embedded by the reviewed renderer")).concat([edge("Subject", renderer.id, "dependsOn", "build", "The renderer produced this document; its executable is not distributed in it"), edge("Subject", "roc-docs-theme", "contains", "", "Shared styling and presentation templates delivered in the rendered documentation")]), coverage: [gap("document-fonts", "The renderer embeds licensed font data/subsets. This inventory identifies the source font distribution, not a separately measured hash for each embedded subset.")] }
		} else if filename.starts_with("gui-${version}-") {
			bundled = "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst"
			if !Path.read_utf8!("cli/main.roc")?.contains(bundled) {
				return fail!("cli/main.roc names another basic-cli than the SBOM of the gui tool")
			}
			host = { ..component("basic-cli", "basic-cli", "0.29.0", "https://github.com/roc-lang/basic-cli/releases/tag/0.29.0", "UPL-1.0"), download: bundled, sha256: "56fe75a1fa52bc45427231ccf098ee877483db6b31c77101482f6d67797d55aa" }
			$fragment = { components: [host], relationships: [edge("Subject", host.id, "contains", "", "Roc links basic-cli's finished host into the gui executable")], coverage: [gap("supplier-sboms", "basic-cli publishes no SBOM of its host. licenses/THIRD_PARTY_LICENSES.md in this archive lists the packages in it.")] }
		} else if filename.starts_with("roc-gui-examples-") {
			# Native compilation is a later consumer operation; a source suite
			# depends on the bundle without containing its host binaries.
			dependency = component("released-platform", "roc-gui platform", version, "https://github.com/lukewilliamboswell/roc-gui/releases/tag/${version}", "UPL-1.0")
			$fragment = { components: [dependency], relationships: [edge("Subject", dependency.id, "dependsOn", "runtime", "Archived application headers fetch the exact released platform bundle")], coverage: [gap("examples-runtime", "The applications, their fixtures and their specifications are included. What the platform links is in the SBOM of its bundle.")] }
		}
		bound = { ..policy, components: $fragment.components.concat([own, compiler]), relationships: $fragment.relationships.concat([edge("Subject", own.id, "contains", "", "First-party code/documentation or release metadata in this deliverable"), edge("Subject", compiler.id, "dependsOn", "build", "Compiler used to produce/check the release, never claimed as shipped code")]), coverage: $fragment.coverage.append(gap("environment-closure", "The reviewed input dispositions distinguish development tools from delivered components. Native build-script/system-library closure remains explicitly bounded by retained production evidence.")) }
		Path.write_utf8!(Path.utf8("${output}/${filename}.composition.json"), Json.to_str(bound))?
	}
	Ok({})
}

component : Str, Str, Str, Str, Str -> Component
component = |id, name, version, identity, license| { id, name, version, identity, license, kind: "library", copyright: "NOASSERTION", attribution: "NOASSERTION", package_url: "", source_refs: [], producer: "NOASSERTION", download: "NOASSERTION", sha256: "", license_url: "", modified: "", target: "", origin: "reviewed" }

edge = |from, to, relation, scope, basis| { from, to, relation, scope, basis }

gap = |scope, reason| { scope, reason, component: "", aspect: "", status: "incomplete", contact: "https://github.com/lukewilliamboswell/roc-gui/issues" }

fail! = |message| {
	Stderr.line!(message)?
	Err(Exit(1))
}

empty_fragment : Fragment
empty_fragment = { components: [], relationships: [], coverage: [] }

empty_native : Native
empty_native = { bundle: empty_fragment, page: empty_fragment, sources: [] }
