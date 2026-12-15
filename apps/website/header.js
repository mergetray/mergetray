// The site header sticks to the top. Once the page scrolls under it, it gets an edge.
const header = document.querySelector("#site-header");
const markStuck = () => header?.classList.toggle("stuck", window.scrollY > 4);
markStuck();
window.addEventListener("scroll", markStuck, { passive: true });
