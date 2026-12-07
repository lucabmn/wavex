export default {
  fetch(request) {
    const url = new URL(request.url);
    url.hostname = "wavex.codes";
    return Response.redirect(url.toString(), 301);
  },
};
