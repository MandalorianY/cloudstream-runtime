# Vendored DEX interpreter

This Apache-2.0 interpreter is derived from [dexvm](https://github.com/tachibana-shin/dexvm), pinned at `38d3438d7e36b5c2c17414029fd36b2d717eefcb`. Keep the upstream LICENSE and source notices with distributions.

The retained subset supplies DEX parsing/execution and Java, Kotlin, Android, OkHttp, JavaScript, JSON, protobuf and reactive compatibility libraries. Host HTTP capabilities are independent of ecosystem APIs. Contexts deny host capabilities by default, and adapters register native contracts per context.

Execution safeguards and original regression fixtures are owned by the parent runtime workspace. Run `cargo test --locked --workspace --lib` from that workspace. Extension SDK operations and settings conventions live in `Adapters`, outside the interpreter.
