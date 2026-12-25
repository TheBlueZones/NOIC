import type { Metadata } from "next";
import { Geist, Geist_Mono } from "next/font/google";
import { WorkbenchDataProvider } from "@/components/workbench/WorkbenchDataProvider";
import "./globals.css";

const geistSans = Geist({
  variable: "--font-geist-sans",
  subsets: ["latin"],
});

const geistMono = Geist_Mono({
  variable: "--font-geist-mono",
  subsets: ["latin"],
});

export const metadata: Metadata = {
  title: "Call Chain Viewer",
  description: "Spring Boot 接口调用链路查看器",
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <body
        className={`${geistSans.variable} ${geistMono.variable} antialiased`}
      >
        <WorkbenchDataProvider>{children}</WorkbenchDataProvider>
      </body>
    </html>
  );
}
