import { createFileRoute } from "@tanstack/react-router";
import { Subscriptions } from "../features/subscriptions/Subscriptions";

export const Route = createFileRoute("/subscriptions")({ component: Subscriptions });
