"""Split a codegen backend_impl.rs (Kotlin/Swift) into single-responsibility
modules, verbatim (FLUX-088). The impl Backend for X block is cut at method
boundaries; groups move to backend_impl/{controls,navigation,component}.rs;
tests move to backend_impl/tests.rs."""
import re, sys, os

src_path = sys.argv[1]
crate = sys.argv[2]           # e.g. flux-codegen-kotlin
type_name = sys.argv[3]       # Kotlin / Swift
src = open(src_path).read()

lines = src.split('\n')
# locate impl block and tests
impl_start = next(i for i, l in enumerate(lines) if l.startswith(f'impl Backend for {type_name}'))
tests_start = next(i for i, l in enumerate(lines) if l.startswith('#[cfg(test)]'))
impl_end = next(i for i in range(tests_start - 1, impl_start, -1) if lines[i] == '}')  # closing brace of impl

header = lines[:impl_start]                     # doc + imports + struct
impl_body = lines[impl_start + 1:impl_end]      # inside impl
tests_src = '\n'.join(lines[tests_start:])      # tests module verbatim

# split impl_body into method/const blocks by top-level "    fn/const" markers
blocks = []
cur = []
for l in impl_body:
    if re.match(r'    (fn |const )', l) and cur:
        # find doc comment lines immediately above already captured in cur
        blocks.append(cur)
        cur = [l]
    else:
        cur.append(l)
if cur:
    blocks.append(cur)

# attribute/doc lines preceding a fn may be attached to the previous block's
# tail; re-attach: a block whose content is only comments/blank belongs to next
merged = []
for b in blocks:
    if merged and all(x.strip() == '' or x.strip().startswith('//') for x in b):
        merged[-1].extend(b)
    else:
        merged.append(b)

def block_name(b):
    m = re.search(r'    (?:fn|const) ([A-Za-z0-9_]+)', b[0])
    return m.group(1) if m else 'unknown'

names = [block_name(b) for b in merged]

GROUPS = {
    'controls': ['INDENT_UNIT', 'CHILD_STEP', 'SCREEN_BODY_STEP', 'ROUTER_CHILDREN_AFTER_CLOSE',
                 'container_spacing', 'container_spacing_axis', 'image_expr', 'button_open',
                 'button_style', 'text_field', 'toggle_open', 'toggle_close', 'form_control',
                 'animation_spec', 'emit_animate', 'theme_extension', 'spacer', 'key_extractor',
                 'if_open', 'int_type', 'float_type', 'bool_type', 'string_type', 'unit_type', 'any_type'],
    'navigation': ['router_open', 'router_close', 'router_destination_close',
                   'router_navigate_expr', 'screen_open', 'screen_close',
                   'for_each_open', 'for_each_close'],
    'component': ['component_body_indent', 'emit_component_header', 'emit_body_open',
                  'emit_component_footer', 'emit_placeholder_component', 'emit_state_cell',
                  'emit_record_type', 'emit_sum_type', 'emit_match'],
}
# facade = everything else (record_type, prelude, escape_text, named_arg, native_name,
# list_literal, list_type, interp_open/close, render_await, unsupported_placeholder)

grouped = {g: [] for g in GROUPS}
facade = []
for b, n in zip(merged, names):
    placed = False
    for g, members in GROUPS.items():
        if n in members:
            grouped[g].append(b)
            placed = True
            break
    if not placed:
        facade.append(b)

MOD_DOC = {
    'controls': 'Leaf-control and motion hooks for the {t} backend: container spacing,\n//! image/button/text/toggle shapes, the `form_control` dispatcher, and the\n//! animation-spec + theme-extension emitters.',
    'navigation': 'Navigation and collection hooks for the {t} backend: the\n//! `NavHost`/`composable` router API, `Screen` destinations, and the\n//! `LazyColumn` ForEach open/close forms.',
    'component': 'Component-declaration hooks for the {t} backend: the\n//! `@Composable fun` header/footer forms, state cells, record/sum type\n//! declarations, and the `when`-based `emit_match`.',
}

base = os.path.dirname(src_path) + '/backend_impl'
os.makedirs(base, exist_ok=True)

for g, blocks in grouped.items():
    if not blocks:
        continue
    body = '\n'.join('\n'.join(b).rstrip() for b in blocks)
    out = f'//! {MOD_DOC[g].format(t=type_name)}\n\n'
    out += 'use std::collections::HashMap;\n\n'
    out += f'use flux_codegen_core::backend::Backend;\nuse flux_codegen_core::emitter::Emitter;\n'
    if crate == 'flux-codegen-kotlin':
        out += 'use flux_codegen_core::model::{{ComponentMeta, native_type}};\nuse flux_codegen_core::primitives::PrimitiveSpec;\nuse flux_parser::{{RecordDecl, TypeDecl}};\n\n'
    else:
        out += 'use flux_codegen_core::model::{{ComponentMeta, native_type}};\nuse flux_codegen_core::primitives::PrimitiveSpec;\nuse flux_parser::{{ExprKind, RecordDecl, TypeDecl}};\n\n'
    out += f'impl Backend for {type_name} {{\n'
    out += body + '\n}\n'
    open(f'{base}/{g}.rs', 'w').write(out)

facade_body = '\n'.join('\n'.join(b).rstrip() for b in facade)
out = '\n'.join(header).rstrip() + '\n\n'
out += f'mod component;\nmod controls;\nmod navigation;\n\n#[cfg(test)]\nmod tests;\n\n'
out += f'impl Backend for {type_name} {{\n' + facade_body + '\n}\n\n' + tests_src.replace('#[cfg(test)]\nmod tests {', '#[cfg(test)]\nmod tests {\n') if False else ''
# simpler: facade keeps original header + mod decls; impl block with facade methods; tests verbatim
out = '\n'.join(header).rstrip() + '\n'
out += '\nmod component;\nmod controls;\nmod navigation;\n\n#[cfg(test)]\nmod tests;\n\n'
out += f'impl Backend for {type_name} {{\n' + facade_body + '\n}\n\n'
out += tests_src + '\n'
open(src_path, 'w').write(out)

# tests.rs: verbatim module content as its own file
m = re.search(r'#\[cfg\(test\)\]\s*\nmod tests \{(.*)\}\s*$', tests_src, re.S)
open(f'{base}/tests.rs', 'w').write(
    '//! Backend unit tests, moved verbatim from the monolith (FLUX-088).\n\n'
    + m.group(1).strip('\n') + '\n')

print('facade fns:', [block_name(b) for b in facade])
for g, blocks in grouped.items():
    print(g, [block_name(b) for b in blocks])
