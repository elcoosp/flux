# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
## [0.1.0] - 2027-01-01

### Bug Fixes
- land the missing adr48 recorded error module by @elcoosp in [#29](https://github.com/elcoosp/flux/pull/29) ([986be3a](https://github.com/elcoosp/flux/commit/986be3a277583dc11aec51b3e34effb8e0076b91))
- LatencyMs::try_from_raw and validating serde (no NaN/inf/negative) by @elcoosp ([6b35b00](https://github.com/elcoosp/flux/commit/6b35b00607d2dc0618b7d775cbe1eb7f0ee51e18))
- exhaustive ceiling match + distinct no-samples verdict by @elcoosp ([649b2cc](https://github.com/elcoosp/flux/commit/649b2ccd7c45ffc0c3097dbb50dfd6b5abfd746d))
- skip dirs in copy_example + epsilon compare for JSON round-trip by @elcoosp ([8fe0f16](https://github.com/elcoosp/flux/commit/8fe0f1612d6b76f7bebaf19ca2939f6804d2db9a))
- encode Alignment as positional record {0: Int} (0=start,1=center,2=end) by @elcoosp ([cdd8760](https://github.com/elcoosp/flux/commit/cdd8760fec68fb30a67aaacffea0a81560c7d20e))

### CI
- wire flux-perf-harness into CI (PRD-J completion) by @elcoosp ([6b5bb75](https://github.com/elcoosp/flux/commit/6b5bb755dbfec7702a8996d5bafc33ca8e322a67))

### Documentation
- backtick UIKit in the driver doc comment by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([2b043df](https://github.com/elcoosp/flux/commit/2b043df70f5b2e6eaa2e36e05cddcae021b9a1d5))

### Features
- split verdict errors to recorded/error by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([5a7d72c](https://github.com/elcoosp/flux/commit/5a7d72cf03cdb86f7b37b6112c5895bc2e7e24bb))
- add verdict write/verify flags to ci_ondevice by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([569c227](https://github.com/elcoosp/flux/commit/569c22700b5077d3d3f6851fa0043eba76ecb1dc))
- re-export the recorded verdict API by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([5936dbe](https://github.com/elcoosp/flux/commit/5936dbee4a50d4556bc44a692f70b63447971bb2))
- add the recorded ADR-0048 verdict artifact by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([e193b6b](https://github.com/elcoosp/flux/commit/e193b6b38d0e3bfb5d3e7b33ae8bc0d18be89007))
- expose adr48_legs scan for verdict recording by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([8d4d7e9](https://github.com/elcoosp/flux/commit/8d4d7e97be4468cff27ba7787d7e1dbe4e8a4002))
- wire the recorded verdict module into adr48 by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([132a518](https://github.com/elcoosp/flux/commit/132a518f39ca27dba0165fcdd671b8c6b29eb9f6))
- add --adr48-decision mode to ci_ondevice by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([d3a0291](https://github.com/elcoosp/flux/commit/d3a02910a25af4b319906150e02a5a4232c27fe7))
- implement the adr48 phase-2 port gate by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([260ada1](https://github.com/elcoosp/flux/commit/260ada1766d36bd55282e62e044d41b2487c2ac0))
- register the adr48 decision gate module by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([455cf5b](https://github.com/elcoosp/flux/commit/455cf5bed7c8d98632b1fe0df0598ef828021948))
- add the ci_scroll example runner by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([225c737](https://github.com/elcoosp/flux/commit/225c73725c0da4afe5b1bdccd22e54bbba433ce3))
- gate the large-list scroll frame budget by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([37a5f0a](https://github.com/elcoosp/flux/commit/37a5f0a088ab89052d9981a90f61879df83810d4))
- add large-list-scroll kind and scenario by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([90099d1](https://github.com/elcoosp/flux/commit/90099d12295eb39dbc31bb76de09d7213361a8f7))
- add Budgets::with_ceiling for tree-size-aware overrides by @elcoosp ([dc7e1ad](https://github.com/elcoosp/flux/commit/dc7e1adecf55cc5dd8c4a8798096fb440f773fc9))
- FLUX-066 wire real on-device render-perf measurements into both hosts by @elcoosp ([57c88fe](https://github.com/elcoosp/flux/commit/57c88fe45292852a0d2151e7dce5e8bfdf1deced))
- stand up render-perf harness core (PRD-J, partial) by @elcoosp ([2c1e26b](https://github.com/elcoosp/flux/commit/2c1e26be7a9ca6115285d137ddb8a9fcde563376))

### Miscellaneous
- mark examples/test-crates as publish = false by @elcoosp ([dbf7254](https://github.com/elcoosp/flux/commit/dbf72549121db11b45575e7112308e92349034a5))
- rustfmt clean-up after F7/F8/F10 patches by @elcoosp ([e41c06c](https://github.com/elcoosp/flux/commit/e41c06c54d970ae41994673f97975086357c23ea))

### Performance
- FLUX-073 save→photon loopback e2e harness + LANE-H CI by @elcoosp ([5a23774](https://github.com/elcoosp/flux/commit/5a237745a0180a327f80586b7ed8cf010e0fda02))

### Refactor
- reduce the ci_ondevice example to argv dispatch by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([7ca65f5](https://github.com/elcoosp/flux/commit/7ca65f5d2de5cf33543542a96ff2f08a40803152))
- extract ci_ondevice verdict to verdict.rs by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([b1e5105](https://github.com/elcoosp/flux/commit/b1e5105ed3cbbb75777538f1d333829231d46c74))
- extract ci_ondevice record loading to records.rs by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([9291ac9](https://github.com/elcoosp/flux/commit/9291ac955c53c275862bbfe38da065d699c9a8db))
- reduce adr48/recorded.rs to the verdict artifact by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([bc53269](https://github.com/elcoosp/flux/commit/bc532690c8b6d4a68f281c27aeea21ccbef3e7a9))
- drop redundant closures in ci_run by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([30a24fa](https://github.com/elcoosp/flux/commit/30a24fa84b4826f5b80d04ce34a481de16635718))
- use is_power_of_two and pin the panic by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([8ff5cc9](https://github.com/elcoosp/flux/commit/8ff5cc9f380346c6350cf47d8ef580c74e724410))
- reduce metric.rs to the module facade by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([69677bd](https://github.com/elcoosp/flux/commit/69677bd2d53e60f6b693b5ee3f3b4ee90050855d))
- extract MetricRecord into metric/record.rs by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([3a8366a](https://github.com/elcoosp/flux/commit/3a8366ae32e98878b6dbefa8cd5d71048609de91))
- extract MetricKind into metric/kind.rs by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([4049a3d](https://github.com/elcoosp/flux/commit/4049a3d3c649013d8b339ade47c81357d5f3d5e7))
- extract Scenario into metric/scenario.rs by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([a6211a2](https://github.com/elcoosp/flux/commit/a6211a216816e2ffa70dded62d99bc3d4d9d675d))
- extract MetricSample into metric/sample.rs by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([82ef036](https://github.com/elcoosp/flux/commit/82ef036c522bfd720ceefdf8efd2af366089de23))
- extract LatencyMs into metric/latency.rs by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([99a6ce7](https://github.com/elcoosp/flux/commit/99a6ce7d88000e57355a0ab7dc0ab0d57315308f))
- move the leg scan into adr48/report.rs by @elcoosp in [#16](https://github.com/elcoosp/flux/pull/16) ([0a648c7](https://github.com/elcoosp/flux/commit/0a648c74ca4de0b73922b2662e77110cd2bbd6f5))
- split adr48 gate from the collection report by @elcoosp in [#16](https://github.com/elcoosp/flux/pull/16) ([f453b68](https://github.com/elcoosp/flux/commit/f453b68851ab20a4ff7aa2d341cc7164b373234f))
- doc backticks and checked mean denominator by @elcoosp in [#15](https://github.com/elcoosp/flux/pull/15) ([44b2850](https://github.com/elcoosp/flux/commit/44b28508d66a92ef7187fea1edbaad2b97d23a78))
- let-else the budget ceiling in evaluate by @elcoosp in [#15](https://github.com/elcoosp/flux/pull/15) ([a2ef12c](https://github.com/elcoosp/flux/commit/a2ef12cdcab82d63edb43807eb11e37af1d5675c))
- derive fixture depth in integer space by @elcoosp in [#15](https://github.com/elcoosp/flux/pull/15) ([670a84a](https://github.com/elcoosp/flux/commit/670a84a2c5f80f09117fd2a7064e32a7f9b3e604))

### Testing
- pin the adr48 recorded split gate and error surface by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([7d6beaf](https://github.com/elcoosp/flux/commit/7d6beafa4d164b42eb3415d47d21476cff157ffb))
- pin the ci_ondevice split gate and argv seam by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([eb7a1ba](https://github.com/elcoosp/flux/commit/eb7a1ba53a25f7c0cb9eab4110cfec724b336cb0))
- pin verdict write-then-verify contract by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([dc0179e](https://github.com/elcoosp/flux/commit/dc0179ebd030d1e9bf9877036ebbe0916d8efcdb))
- backtick the item names in the gate doc by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([e4159e1](https://github.com/elcoosp/flux/commit/e4159e172d08a2306e2a8ed7febbed84e61699d6))
- pin the recorded verdict round-trip and drift by @elcoosp in [#24](https://github.com/elcoosp/flux/pull/24) ([64421eb](https://github.com/elcoosp/flux/commit/64421ebdcd00dce9854badc4915bc9127b177124))
- pin the adr48 split gate and decision corpus by @elcoosp in [#16](https://github.com/elcoosp/flux/pull/16) ([327fdfe](https://github.com/elcoosp/flux/commit/327fdfebbc1e53aa5758ec3a65baa807cf1d8fbe))
- pin android dirty/full size record emitters by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([36226e4](https://github.com/elcoosp/flux/commit/36226e4bbf25f0acd47f4fc0fef56570e8ee083d))
- pin the adr48 phase-2 gate decisions by @elcoosp in [#14](https://github.com/elcoosp/flux/pull/14) ([a4a87dc](https://github.com/elcoosp/flux/commit/a4a87dc153d0de6fa60c6caf6934abe76e6979b4))
- pin the host record contract for both iOS tiers by @elcoosp in [#8](https://github.com/elcoosp/flux/pull/8) ([ab2a1a3](https://github.com/elcoosp/flux/commit/ab2a1a320ba6657adca99ad8521940c6529ad008))
- bench scroll frames through the real dev loop by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([2e5a66f](https://github.com/elcoosp/flux/commit/2e5a66fabc5212fb1026a9ca8729c58430282389))
- pin the flux-056 scroll budget gate end to end by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([52d68f1](https://github.com/elcoosp/flux/commit/52d68f1cbffe3030289b2a395393a46dae628d48))
- JSON deserialize rejects negative/NaN/infinite latency by @elcoosp ([6dd3a6f](https://github.com/elcoosp/flux/commit/6dd3a6f52a6e29f12427d98721fe49c6ebb45297))

### build
- add the tempfile dev-dep for the verdict gate by @elcoosp in [#28](https://github.com/elcoosp/flux/pull/28) ([8558841](https://github.com/elcoosp/flux/commit/855884119f4f85f4f29f2488d51f2257f21037b2))
- add flux-devserver dev-dep and scroll bench target by @elcoosp in [#7](https://github.com/elcoosp/flux/pull/7) ([06c23a1](https://github.com/elcoosp/flux/commit/06c23a156baf7f686ecfb87508570dfbe817f595))
**Full Changelog**: https://github.com/elcoosp/flux/releases/tag/v0.1.0
