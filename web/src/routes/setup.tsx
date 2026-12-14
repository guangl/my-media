import { createFileRoute } from "@tanstack/react-router";
import { Setup } from "../features/setup/Setup";

export const Route = createFileRoute("/setup")({ component: Setup });
