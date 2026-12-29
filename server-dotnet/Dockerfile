# https://hub.docker.com/_/microsoft-dotnet
FROM mcr.microsoft.com/dotnet/sdk:10.0-alpine AS build
WORKDIR /source

COPY client-dotnet/Directory.Build.props client-dotnet/
COPY client-dotnet/SignalR.Protobuf/ client-dotnet/SignalR.Protobuf/
COPY client-dotnet/MusicX.Shared/ client-dotnet/MusicX.Shared/
COPY server-dotnet/MusicX.Server/ server-dotnet/MusicX.Server/

WORKDIR /source/server-dotnet/MusicX.Server
RUN dotnet restore -r linux-musl-x64
RUN dotnet publish -c release -o /app -r linux-musl-x64 --self-contained false --no-restore

# final stage/image
FROM mcr.microsoft.com/dotnet/aspnet:10.0-alpine-amd64
WORKDIR /app
COPY --from=build /app ./

# See: https://github.com/dotnet/announcements/issues/20
# Uncomment to enable globalization APIs (or delete)
# ENV \
#     DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=false \
#     LC_ALL=en_US.UTF-8 \
#     LANG=en_US.UTF-8
# RUN apk add --no-cache icu-libs

RUN mkdir files

ENTRYPOINT ["./MusicX.Server"]