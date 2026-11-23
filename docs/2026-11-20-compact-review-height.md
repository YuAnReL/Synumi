# Compact Review height

The Windows Review box follows the height of the editable suggestion, so a one-line draft takes up less space. The text area has 10 pixels of clearance above and below it, inside the border. With the default line height the box measures 46 pixels for one line and 70 pixels for two lines. Longer drafts scroll within the text area. The kite button fills the box vertically.

The renderer reports changes in the visible Review height to the native host. The host accepts bounded heights for the matching active review and repositions the window using its existing input anchor and screen bounds, including on scaled displays. The resize command is available only in the Review window. This change uses the existing review and approval flow and requires no settings or data migration.

The Windows x64 preview was rebuilt. In WebView2, layout checks measured the clearance and verified scrolling above two lines. In the native preview, opening a sample from Edge, adding a line, and removing it changed the measured window height from 46 to 70 and back to 46 pixels. These checks used a local test provider.
