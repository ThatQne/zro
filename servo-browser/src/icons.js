// Use the image decoder for our own icons: inline SVG in Servo 0.9
// can disappear or lose the surrounding HTML's currentColor. Leave React
// ownership of the source SVG and all its event targets intact.
(() => {
  const icons = new WeakMap();
  function draw(svg) {
    if (!svg.isConnected || svg.localName !== 'svg') return;
    const color = getComputedStyle(svg).color;
    const shape = svg.cloneNode(true);
    shape.removeAttribute('class');
    shape.removeAttribute('style');
    shape.removeAttribute('xmlns');
    const text = shape.outerHTML.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"').replace(/currentColor/gi, color);
    let image = icons.get(svg);
    if (!image) {
      image = document.createElement('img');
      image.alt = '';
      image.draggable = false;
      image.setAttribute('aria-hidden', 'true');
      image.style.pointerEvents = 'none';
      image.style.flexShrink = '0';
      image.className = svg.getAttribute('class') || '';
      icons.set(svg, image);
    }
    image.width = Number(svg.getAttribute('width')) || 16;
    image.height = Number(svg.getAttribute('height')) || 16;
    image.src = 'data:image/svg+xml,' + encodeURIComponent(text);
    if (image.nextSibling !== svg) svg.before(image);
    svg.style.display = 'none';
  }
  const observer = new MutationObserver(records => {
    const todo = new Set();
    for (const record of records) {
      for (const node of record.removedNodes) icons.get(node)?.remove();
      for (const node of record.addedNodes) {
        if (node.nodeType !== 1 || node.localName === 'img') continue;
        if (node.localName === 'svg') todo.add(node);
        else node.querySelectorAll('svg').forEach(svg => todo.add(svg));
      }
    }
    if (todo.size) requestAnimationFrame(() => todo.forEach(draw));
  });
  observer.observe(document.documentElement, { childList: true, subtree: true });
})();
