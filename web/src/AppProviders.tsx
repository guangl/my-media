import { MantineProvider } from "@mantine/core";
import type { MantineColorSchemeManager } from "@mantine/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { theme } from "./features/ui/theme";

export function createQueryClient() {
  return new QueryClient({ defaultOptions: { queries: { staleTime: 15000, retry: false } } });
}

type ProviderProps = {
  client: QueryClient;
  children: ReactNode;
  colorSchemeManager?: MantineColorSchemeManager;
};

export function AppProviders({ client, children, colorSchemeManager }: ProviderProps) {
  return (
    <MantineProvider
      theme={theme}
      defaultColorScheme="auto"
      colorSchemeManager={colorSchemeManager}
    >
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    </MantineProvider>
  );
}
