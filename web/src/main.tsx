import { Check, ChevronDown } from "lucide-react";
import { createRoot } from "react-dom/client";
import { MantineProvider, Select } from "@mantine/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRouter, RouterProvider } from "@tanstack/react-router";
import { installValidation } from "./validation";
import { routeTree } from "./routeTree.gen";
import "@mantine/core/styles.css";
import "./style.css";

installValidation();
const router = createRouter({ routeTree });
const client = new QueryClient({ defaultOptions: { queries: { staleTime: 15000, retry: false } } });
createRoot(document.getElementById("root")!).render(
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
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </MantineProvider>,
);
