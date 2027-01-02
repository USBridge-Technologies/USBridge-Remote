// Serves the browser client: the files of ./public, which assemble.sh puts
// together, with headers of our own.

// Crawling stays allowed on purpose: a Disallow would stop Google from ever
// fetching the pages and seeing X-Robots-Tag: noindex, so the URLs already
// in its index would stay there (shown without a snippet). noindex is what
// removes them.
const ROBOTS_TXT = `# USBridge web client (an app, not a website).
# The USBridge website is https://www.usbridge.io/
# Every page here is served with X-Robots-Tag: noindex.
User-agent: *
Allow: /
`;

// Pages of the client before this one. What follows the # goes along.
const MOVED = new Set(["/gui", "/gui.html"]);

function answered(response, url) {
  const headers = new Headers(response.headers);
  // The client is an app, not a site -- the site is www.usbridge.io, and once
  // this one outranked it in Google.
  headers.set("X-Robots-Tag", "noindex, follow, noarchive");
  headers.set("X-Content-Type-Options", "nosniff");
  // Nobody may put the client into a page of their own, or learn from where
  // in it somebody came.
  headers.set("Content-Security-Policy", "frame-ancestors 'none'");
  headers.set("Referrer-Policy", "no-referrer");
  // A build names its program and script by their content (?v=...); all else
  // is asked for anew, or an old page would stay after a deployment.
  const named = response.ok && url.searchParams.has("v");
  headers.set("Cache-Control", named ? "public, max-age=31536000, immutable" : "no-cache");
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/robots.txt") {
      return answered(new Response(ROBOTS_TXT, { headers: { "Content-Type": "text/plain; charset=utf-8" } }), url);
    }
    if (MOVED.has(url.pathname)) {
      return answered(new Response(null, { status: 302, headers: { Location: "/" } }), url);
    }
    return answered(await env.ASSETS.fetch(request), url);
  },
};
