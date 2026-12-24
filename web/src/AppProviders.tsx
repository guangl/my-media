import { Check, ChevronDown } from "lucide-react";
import { MantineProvider, Select } from "@mantine/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";

export function createQueryClient() {
  return new QueryClient({ defaultOptions: { queries: { staleTime: 15000, retry: false } } });
}

export function AppProviders({ client, children }: { client: QueryClient; children: ReactNode }) {
  return (
    <MantineProvider
      theme={{
        components: {
          Select: Select.extend({
            defaultProps: {
              allowDeselect: false,
              rightSection: <ChevronDown size={16} aria-hidden />,
              rightSectionPointerEvents: "none",
              maxDropdownHeight: 300,
              comboboxProps: { offset: 6, shadow: "lg", zIndex: 400 },
              renderOption: ({ option, checked }) => (
                <span className="choice" data-value={option.value}>
                  {option.label}
                  {checked && <Check size={16} aria-hidden />}
                </span>
              ),
            },
          }),
        },
        primaryColor: "cyan",
        defaultRadius: "md",
        fontFamily: "inherit",
      }}
      defaultColorScheme="auto"
    >
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    </MantineProvider>
  );
}
