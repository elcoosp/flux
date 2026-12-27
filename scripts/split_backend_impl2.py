"""Split a codegen backend_impl.rs into single-responsibility modules (FLUX-088).

Rust forbids multiple `impl Trait for T` blocks (E0119), so long method bodies
move verbatim to submodule free functions and the single impl block delegates
with one-line calls. `Self::` inside moved bodies rewrites to `<Type>::`."""
import re, sys, os, subprocess

src_path, crate, type_name = sys.argv[1], sys.argv[2], sys.argv[3]
src = subprocess.run(['git','show',f'HEAD:{src_path}'],capture_output=True,text=True).stdout

lines = src.split('\n')
impl_start = next(i for i, l in enumerate(lines) if l.startswith(f'impl Backend for {type_name}'))
tests_start = next(i for i, l in enumerate(lines) if l.startswith('#[cfg(test)]'))
impl_end = next(i for i in range(tests_start - 1, impl_start, -1) if lines[i] == '}')
header = lines[:impl_start]
impl_body = lines[impl_start + 1:impl_end]
tests_src = '\n'.join(lines[tests_start:])

blocks, cur = [], []
for l in impl_body:
    if re.match(r'    (fn |const )', l):
        # absorb the doc/attr lines immediately above into this block
        take = 0
        for j in range(len(cur) - 1, -1, -1):
            t = cur[j].strip()
            if t.startswith('///') or t.startswith('#['):
                take += 1
            else:
                break
        if take:
            head = cur[len(cur) - take:]
            cur = cur[:len(cur) - take]
        else:
            head = []
        if cur:
            blocks.append(cur)
        cur = head + [l]
    else:
        cur.append(l)
if cur:
    blocks.append(cur)
merged = [b for b in blocks if any(x.strip() for x in b)]

def block_name(b):
    m = re.search(r'    (?:fn|const) ([A-Za-z0-9_]+)', b[0])
    return m.group(1) if m else 'unknown'

GROUPS = {
    'controls': ['container_spacing', 'container_spacing_axis', 'image_expr', 'button_open',
                 'text_field', 'toggle_open', 'key_extractor', 'animation_spec',
                 'emit_animate', 'theme_extension', 'form_control'],
    'navigation': ['router_open', 'router_destination_close', 'router_navigate_expr',
                   'screen_open', 'for_each_open'],
    'component': ['emit_component_header', 'emit_state_cell', 'emit_record_type',
                  'emit_sum_type', 'emit_match'],
    'syntax': ['record_type', 'prelude', 'escape_text', 'named_arg', 'native_name',
               'list_literal', 'list_type', 'render_await', 'unsupported_placeholder',
               'interp_open', 'interp_close'],
}
sub = {g: [] for g in GROUPS}
facade = []
for b in merged:
    n = block_name(b)
    hit = False
    for g, members in GROUPS.items():
        if n in members:
            sub[g].append(b); hit = True; break
    if not hit:
        facade.append(b)

base = os.path.dirname(src_path) + '/backend_impl'
os.makedirs(base, exist_ok=True)

MOD_DOC = {
 'controls': ('SwiftUI' if 'swift' in crate else 'Compose')
             + ' leaf-control and motion logic for the '
             + type_name + ' backend: container spacing, image/button/text/toggle'
             + ' shapes, the `form_control` dispatcher, animation specs, and the'
             + ' theme extension.',
 'navigation': 'Navigation and collection logic for the ' + type_name + ' backend:'
             + ' the router open/close forms, `Screen` destinations, and the'
             + ' ForEach open shape.',
 'component': 'Component-declaration logic for the ' + type_name + ' backend: the'
             + ' component header/footer forms, state cells, record/sum type'
             + ' declarations, and the `emit_match` renderer.',
 'syntax': 'Native spelling helpers for the ' + type_name + ' backend: scalar'
            + ' type names, the import prelude, text escaping, named arguments,'
            + ' list/interpolation forms, and the registry view-name lookup.',
}

def imports_for(body, type_name):
    probe0 = re.sub(r'flux_parser::\w+', '', body)
    probe0 = re.sub(r'flux_codegen_core::\w+(::\w+)*', '', probe0)
    parts = []
    if re.search(rf'\b{type_name}::\w', probe0) or f"Emitter<'_, {type_name}>" in body:
        parts.append('use crate::backend_impl::%s;' % type_name)
    if re.search(rf'\b{type_name}::[A-Z]', body):
        parts.append('use flux_codegen_core::backend::Backend;')
    if 'Emitter<' in body:
        parts.append('use flux_codegen_core::emitter::Emitter;')
    if re.search(r'\bHashMap\b', body):
        parts.append('use std::collections::HashMap;')
    model = []
    if re.search(r'\bComponentMeta\b', probe0): model.append('ComponentMeta')
    if re.search(r'\bnative_type\b', probe0): model.append('native_type')
    if model: parts.append('use flux_codegen_core::model::{%s};' % ', '.join(model))
    prim = []
    if re.search(r'\bPrimitiveSpec\b', probe0): prim.append('PrimitiveSpec')
    if re.search(r'\bDesignToken\b', probe0): prim.append('DesignToken')
    if prim: parts.append('use flux_codegen_core::primitives::{%s};' % ', '.join(prim))
    probe = re.sub(r'flux_parser::\w+', '', body)
    probe = re.sub(r'flux_codegen_core::\w+(::\w+)*', '', probe)
    fp = []
    if re.search(r'\bExpr\b(?!Kind)', probe): fp.append('Expr')
    if re.search(r'\bExprKind\b', probe): fp.append('ExprKind')
    if re.search(r'\bRecordDecl\b', probe): fp.append('RecordDecl')
    if re.search(r'\bTypeDecl\b', probe): fp.append('TypeDecl')
    if fp: parts.append('use flux_parser::{%s};' % ', '.join(fp))
    return '\n'.join(parts) + '\n'

delegations = []
for g, blocks in sub.items():
    if not blocks: continue
    body = '\n\n'.join('\n'.join(b).rstrip() for b in blocks)
    body = re.sub(r'\bSelf::', f'{type_name}::', body)
    body = re.sub(r'\bnative_type::<Self>', f'native_type::<{type_name}>', body)
    body = re.sub(r"Emitter<'_, Self>", f"Emitter<'_, {type_name}>", body)
    # `Self::X` where X is a trait DEFAULT method (not overridden by this
    # backend) must resolve through the trait, not the concrete type.
    if type_name == 'Swift':
        body = body.replace('Swift::container_spacing_axis(',
                            '<Swift as Backend>::container_spacing_axis(')
    body = re.sub(r'^(    )fn ', r'\1pub(crate) fn ', body, flags=re.M)
    out = f'//! {MOD_DOC[g]}\n\n' + imports_for(body, type_name) + '\n' + body + '\n'
    open(f'{base}/{g}.rs', 'w').write(out)
    for b in blocks:
        text = '\n'.join(b).replace('\n', ' ')
        sig = re.search(r'fn ([A-Za-z0-9_]+)\((.*?)\)(\s*->\s*([^{]+))?\s*\{', text)
        if sig is None:
            print('NO SIG for block:', block_name(b), '| first line:', b[0][:80])
            raise SystemExit(1)
        name, params, ret = sig.group(1), sig.group(2).strip(), (sig.group(3) or '')
        pl, depth, cur = [], 0, ''
        for ch in params:
            if ch in '<([':
                depth += 1
            if ch in '>)]':
                depth -= 1
            if ch == ',' and depth == 0:
                pl.append(cur); cur = ''
            else:
                cur += ch
        if cur.strip():
            pl.append(cur)
        args = []
        for p_raw in pl:
            p = p_raw.strip()
            pm = re.match(r'(_?)(\w+)\s*:', p)
            if pm:
                args.append((pm.group(1) or '') + pm.group(2))
            else:
                args.append(p.split(':')[0].strip())
        call_args = ', '.join(args)
        # rebuild a pretty signature: params verbatim from source
        raw_params = re.search(r'fn %s\(' % name, '\n'.join(b))
        params_verbatim = re.search(r'fn %s \((.*?)\)' % name, '\n'.join(b), re.S)
        psig = re.search(r'fn %s\((.*?)\)(\s*->\s*([^{]+))?\s*\{' % name, '\n'.join(b).replace('\n', ' '), re.S)
        params_src = psig.group(1) if psig else ''
        delegations.append((name, params_src, ret, g, call_args))

facade_body = []
for b in facade:
    facade_body.append('\n'.join(b).rstrip())
facade_map = {n: '\n\n'.join(facade_body) for n in []}
facade_text = '\n\n'.join(facade_body)

header_text = '\n'.join(header)
facade_probe = facade_text + '\n'.join(f'    fn {n}({p}){r} {{ \n            {g}::{n}({a})\n    }}' for (n, p, r, g, a) in delegations)
header_lines = []
for hl in header_text.split('\n'):
    if hl.startswith('use ') and '::{' in hl:
        continue  # rebuilt below
    if hl.startswith('use '):
        # single-path use: keep only if id used
        ident = hl.split('::')[-1].rstrip(';').split(' as ')[0]
        if ident == 'Backend' or re.search(rf'\b{ident}\b', facade_probe):
            header_lines.append(hl)
        continue
    header_lines.append(hl)
# rebuild the braced use lines
def rebuild_use(line_src):
    m = re.match(r'use ([\w:]+)::\{([^}]*)\};', line_src)
    if not m:
        return line_src
    path, ids = m.group(1), [i.strip() for i in m.group(2).split(',')]
    kept = [i for i in ids if re.search(rf'\b{i.split(" as ")[0]}\b', facade_probe)]
    if not kept:
        return None
    return f'use {path}::{{{", ".join(kept)}}};'
kept_group_uses = []
for hl in header_text.split('\n'):
    if hl.startswith('use ') and '::{' in hl:
        r = rebuild_use(hl)
        if r: kept_group_uses.append(r)
out = '\n'.join(header_lines) + '\n'
for u in kept_group_uses:
    if u not in '\n'.join(header_lines):
        out = out + u + '\n'
out += '\nmod component;\nmod controls;\nmod navigation;\nmod syntax;\n\n#[cfg(test)]\nmod tests;\n\n'
impl_lines = [facade_text]
for (name, params_src, ret, g, call_args) in delegations:
    params_fmt = params_src.strip()
    impl_lines.append(
        f'    fn {name}({params_fmt}){ret} {{\n        {g}::{name}({call_args})\n    }}')
out += f'impl Backend for {type_name} {{\n' + '\n\n'.join(impl_lines) + '\n}\n'
open(src_path, 'w').write(out)

m = re.search(r'#\[cfg\(test\)\]\s*\nmod tests \{(.*)\}\s*$', tests_src, re.S)
open(f'{base}/tests.rs', 'w').write(
    '//! Backend unit tests, moved verbatim from the monolith (FLUX-088).\n\n'
    + m.group(1).strip('\n') + '\n')

print('delegations:')
for d in delegations:
    print('  ', d[0], '<-', d[3], '| args:', d[4])
