// RoValra can move nodes owned by the Marketplace React tree. When opening
// the cart, React may try to remove one from its former parent and unmount
// the whole catalog on NotFoundError. Never remove it from a new owner.
(() => {
  if (window !== top || location.hostname !== "www.roblox.com" ||
      !/^\/(?:[a-z]{2}(?:-[a-z]{2})?\/)?catalog\/?$/i.test(location.pathname)) return;
  const remove = Node.prototype.removeChild;
  Node.prototype.removeChild = function removeChild(child) {
    try {
      return remove.call(this, child);
    } catch (error) {
      if (error.name === "NotFoundError" && this instanceof Element &&
          this.closest("#catalog-react-container, #catalog-react-page") &&
          document.querySelector("#rovalra-privacy-toggle-navbtn, #rovalra-sidebar-collapse-button, #rovalra-account-switcher-navbtn")) {
        return child;
      }
      throw error;
    }
  };
})();
