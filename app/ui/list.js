// Loads the shared Turtlebox list (turtlebox-ui/tb-list-dom.js, an ES module) for the classic scripts in this folder.
// app.js waits for `tb-list-ready` (see tbListReady) before it draws a list.
import { mountList } from './turtlebox-ui/tb-list-dom.js';
window.tbList = { mountList };
window.dispatchEvent(new Event('tb-list-ready'));
