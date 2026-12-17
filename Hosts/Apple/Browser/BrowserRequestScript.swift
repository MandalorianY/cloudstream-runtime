/// The main document exposes deferred fetch; verification subframes keep native browser APIs.
enum BrowserRequestScript {
	static func frameObserver(channel: String) -> String {
		"""
		(() => {
		  // Native media loads may never appear in WebKit resource timing.
		  // Report only a selected, loading resource, never an unused source candidate.
		  const observed = new WeakMap();
		  const reportMedia = event => {
		    const element = event.target;
		    if (!(element instanceof HTMLMediaElement) || !element.currentSrc) return;
		    const url = element.currentSrc;
		    if (!url.toLowerCase().startsWith('https://') || observed.get(element) === url) return;
		    observed.set(element, url);
		    window.webkit.messageHandlers.\(channel).postMessage({kind:'request', media:true, url,
		      method:'GET', headers:[['Referer', location.href]]});
		  };
		  document.addEventListener('loadstart', reportMedia, true);
		  document.addEventListener('loadedmetadata', reportMedia, true);
		  if (window === window.top) return;
		  new PerformanceObserver(list => {
		    for (const entry of list.getEntries()) {
		      try {
		        window.webkit.messageHandlers.\(channel).postMessage({kind:'request', url:entry.name,
		          method:'GET', headers:[['Referer', location.href]]});
		      } catch (_) {}
		    }
		  }).observe({type:'resource', buffered:true});
		})();
		"""
	}

	static func source(channel: String, interceptsFetch: Bool) -> String {
		"""
		(() => {
		  const send = (url, method, headers, deferred = false) => {
		    try {
		      return window.webkit.messageHandlers.\(channel).postMessage({
		        kind:'request', url:new URL(url, location.href).href,
		        method:method || 'GET', headers:Array.from(new Headers(headers || {}).entries()), deferred
		      });
		    } catch (_) {}
		  };
		  const fetch = window.fetch;
		  window.fetch = function(input, init) {
		    const request = input instanceof Request;
		    const method = init?.method || (request ? input.method : 'GET');
		    const address = new URL(request ? input.url : input, location.href);
		    const deferred = \(interceptsFetch ? "true" : "false") &&
		      ['GET', 'HEAD'].includes(method.toUpperCase()) && address.protocol === 'https:';
		    const decision = send(address.href, method, init?.headers || (request ? input.headers : {}), deferred);
		    if (deferred) {
		      const originalThis = this, originalArgs = arguments;
		      return Promise.resolve(decision).then(response => {
		        if (!response) return fetch.apply(originalThis, originalArgs);
		        const headers = new Headers(response.headers);
		        if (response.mime && !headers.has('content-type')) {
		          headers.set('content-type', response.mime + (response.encoding ? '; charset=' + response.encoding : ''));
		        }
		        const bytes = Uint8Array.from(atob(response.body), char => char.charCodeAt(0));
		        return new Response([101, 204, 205, 304].includes(response.status) || method === 'HEAD' ? null : bytes,
		          {status:response.status, statusText:response.reason, headers});
		      });
		    }
		    return fetch.apply(this, arguments);
		  };
		  const open = XMLHttpRequest.prototype.open;
		  const sendRequest = XMLHttpRequest.prototype.send;
		  const setHeader = XMLHttpRequest.prototype.setRequestHeader;
		  XMLHttpRequest.prototype.open = function(method, url) {
		    this.__nativeRequest = {method, url, headers:[]};
		    return open.apply(this, arguments);
		  };
		  XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
		    this.__nativeRequest?.headers.push([name, value]);
		    return setHeader.apply(this, arguments);
		  };
		  XMLHttpRequest.prototype.send = function() {
		    const r = this.__nativeRequest;
		    if (r) send(r.url, r.method, r.headers);
		    return sendRequest.apply(this, arguments);
		  };
		  new PerformanceObserver(list => {
		    for (const entry of list.getEntries()) {
		      if (!['fetch', 'xmlhttprequest'].includes(entry.initiatorType)) send(entry.name, 'GET', {});
		    }
		  }).observe({type:'resource', buffered:true});
		})();
		"""
	}

}
