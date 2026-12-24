designing espforge-core

blink.espf.txt -> RawProject -> ResolvedProject -> emit (eg. main,generated.rs)

choose template from esp-generate directory

maybe create a templates directory based on esp-generate
(created from esp-generate tool, but do not want esp-generate dependency)
maybe use templating like  minijinja2 to fill in the template which chip
specific stuff, dependencies and generated generated.rs
