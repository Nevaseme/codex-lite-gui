// Executed in WebView2's isolated client world. Page content is always data.
(action, selector, value) => {
    const visible = e => e && e.isConnected && e.getClientRects().length &&
        e.checkVisibility({checkOpacity: true, checkVisibilityCSS: true}) &&
        !e.closest('[inert],[aria-hidden=true]');
    const clean = s => (s || '').slice(0, 300).replace(/\s+/g, ' ').trim().slice(0, 88);
    const editable = 'textarea,input:not([type]),input[type=text],input[type=search]';
    const buttons = 'a[href],button,input[type=submit],[role=button],input[type=checkbox],input[type=radio]';
    const controls = buttons + ',' + editable + ',select';
    const allowedLink = e => {
        if (!e.matches('a')) return true;
        try {
            const u = new URL(e.href);
            return !e.hasAttribute('download') && (!e.target || e.target === '_self') &&
                /^https?:$/.test(u.protocol) && !u.username && !u.password && u.origin === location.origin;
        } catch { return false; }
    };
    function label(e) {
        return clean(e.getAttribute('aria-label') || e.labels?.[0]?.innerText ||
            e.placeholder || (e.matches(buttons) ? e.innerText : '') || e.title || e.name || e.id);
    }
    function identity(e) {
        return [e.tagName, e.type, label(e), e.href || '', e.id, e.name].join('\n');
    }
    const state = globalThis.__liteHandles ??= {items: new Map(), revision: 0};
    function inspect() {
        state.items.clear();
        const prefix = '@' + (++state.revision) + '.';
        const lines = [clean(document.title), 'scroll ' + Math.round(scrollY) + '/' +
            Math.max(0, document.documentElement.scrollHeight - innerHeight)];
        let size = 0, scanned = 0;
        for (const e of document.querySelectorAll(controls)) {
            if (++scanned > 512 || size >= 2300 || state.items.size >= 40) {
                lines.push('… scroll or use read_page'); break;
            }
            if (!visible(e) || e.matches(':disabled,[aria-disabled=true]') || !allowedLink(e)) continue;
            const rect = e.getBoundingClientRect();
            if (rect.bottom <= 0 || rect.top >= innerHeight || rect.right <= 0 || rect.left >= innerWidth) continue;
            const id = prefix + (state.items.size + 1);
            const type = e.matches('a') ? 'link' : e.matches('button,[role=button],input[type=submit]') ? 'button' : e.type;
            let line = id + ' ' + type + ' ' + label(e);
            if (/^(checkbox|radio)$/.test(type)) line += e.checked ? ' [x]' : ' [ ]';
            if (e.matches('select')) {
                for (let i = 0; i < Math.min(8,e.options.length); i++) line += ' | ' + clean(e.options[i].label);
            }
            if (size + line.length > 3000) { lines.push('…'); break; }
            lines.push(line);
            size += line.length;
            state.items.set(id, [new WeakRef(e), identity(e)]);
        }
        return lines.join('\n');
    }
    if (action === 'inspect') return inspect();
    if (action === 'scroll') {
        if (!['up','down','top','bottom'].includes(value)) throw Error('Bad direction');
        const y = value === 'top' ? 0 : value === 'bottom' ? document.documentElement.scrollHeight :
            scrollY + (value === 'up' ? -1 : 1) * innerHeight * .85;
        window.scrollTo({top:y,behavior:'instant'});
        return inspect();
    }
    function resolve(selector) {
        let e;
        if (selector.startsWith('@')) {
            const ref = state.items.get(selector);
            e = ref?.[0].deref();
            if (!e || identity(e) !== ref[1]) throw Error('Expired target');
        } else {
            const matches = document.querySelectorAll(selector);
            if (matches.length !== 1) throw Error('Use a unique selector');
            e = matches[0];
        }
        if (!visible(e) || e.matches(':disabled,[aria-disabled=true]')) throw Error('Target unavailable');
        return e;
    }
    function safeButton(b) {
        if (!b.matches('button,[role=button],input[type=submit]') || b.matches('a,[download]')) return false;
        if (!b.form || b.type !== 'submit') return true;
        const target = b.formTarget || b.form.target || document.querySelector('base')?.target;
        const action = b.hasAttribute('formaction') ? b.formAction : b.form.action;
        return (!target || target === '_self') && new URL(action, location.href).origin === location.origin;
    }
    const e = resolve(selector);
    if (action === 'click' && e.matches(buttons) && allowedLink(e) &&
        (!e.matches('button,input[type=submit]') || safeButton(e))) {
        e.click();
        return 'Clicked';
    }
    if ((action === 'type' || action === 'fill_submit') && e.matches(editable) && ['text','search','textarea'].includes(e.type) &&
        !e.readOnly && !/password|one-time-code|cc-/.test(e.autocomplete)) {
        const [text, button] = action === 'type' ? [value] : JSON.parse(value);
        const submit = button == null ? null : resolve(button);
        if (submit && (!safeButton(submit) || (e.form && e.form !== submit.form))) {
            throw Error('Choose a submit button on this form');
        }
        const key = submit && identity(submit);
        e.value = text;
        e.dispatchEvent(new Event('input', {bubbles:true}));
        e.dispatchEvent(new Event('change', {bubbles:true}));
        if (!submit) return 'Entered text';
        // Page event handlers can swap or retarget either element.
        if (resolve(button) !== submit || resolve(selector) !== e || e.value !== text ||
            key !== identity(submit) || !safeButton(submit) || (e.form && e.form !== submit.form)) {
            throw Error('Form changed after typing. Inspect before submitting.');
        }
        submit.click();
        return 'Clicked once. Page text:\n' + clean(document.title) + '\n' +
            (document.body?.innerText ?? '').slice(0, 1400);
    }
    if (action === 'select' && e.matches('select:not([multiple])')) {
        const choices = Array.from(e.options).filter(o => o.label === value && !o.matches(':disabled'));
        if (choices.length !== 1) throw Error('Use a unique option label');
        e.selectedIndex = choices[0].index;
        e.dispatchEvent(new Event('input', {bubbles:true}));
        e.dispatchEvent(new Event('change', {bubbles:true}));
        return 'Selected';
    }
    throw Error('Unsupported control');
}
