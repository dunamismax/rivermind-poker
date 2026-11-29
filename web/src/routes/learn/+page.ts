// A content page (P6.7): rendered on the server, so a reader, a search engine and a link
// preview get the whole page without running its script. The lobby and the guest's own
// pages render in the browser alone (+layout.ts).
export const ssr = true;
