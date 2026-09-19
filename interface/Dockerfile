FROM node:22-slim AS build
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY . .
ARG VITE_SHOPIFY_API_KEY
ARG VITE_DAEMON_URL
ENV VITE_SHOPIFY_API_KEY=$VITE_SHOPIFY_API_KEY
ENV VITE_DAEMON_URL=$VITE_DAEMON_URL
RUN npm run build

FROM nginx:alpine
COPY --from=build /app/dist /usr/share/nginx/html
COPY nginx.conf /etc/nginx/conf.d/default.conf
EXPOSE 8080
