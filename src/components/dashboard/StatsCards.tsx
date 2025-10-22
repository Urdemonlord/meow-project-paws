import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { FolderKanban, CheckCircle2, Clock, Users } from "lucide-react";
import { Skeleton } from "@/components/ui/skeleton";
import { useProjectStats } from "@/hooks/useProjectStats";

export const StatsCards = () => {
  const { data: stats, isLoading } = useProjectStats();

  const resolvedStats =
    stats ?? {
      totalProjects: 0,
      completedTasks: 0,
      pendingTasks: 0,
      teamMembers: 0,
    };

  const cards = [
    {
      title: "Total Projects",
      value: resolvedStats.totalProjects,
      icon: FolderKanban,
      color: "text-primary",
    },
    {
      title: "Completed Tasks",
      value: resolvedStats.completedTasks,
      icon: CheckCircle2,
      color: "text-green-500",
    },
    {
      title: "Pending Tasks",
      value: resolvedStats.pendingTasks,
      icon: Clock,
      color: "text-yellow-500",
    },
    {
      title: "Team Members",
      value: resolvedStats.teamMembers,
      icon: Users,
      color: "text-secondary",
    },
  ];

  return (
    <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-4">
      {cards.map((card, index) => (
        <Card key={card.title} className="glass animate-fade-in" style={{ animationDelay: `${index * 100}ms` }}>
          <CardHeader className="flex flex-row items-center justify-between pb-2">
            <CardTitle className="text-sm font-medium text-muted-foreground">
              {card.title}
            </CardTitle>
            <card.icon className={`h-5 w-5 ${card.color}`} />
          </CardHeader>
          <CardContent>
            {isLoading ? (
              <Skeleton className="h-8 w-16" />
            ) : (
              <div className="text-3xl font-bold">{card.value}</div>
            )}
          </CardContent>
        </Card>
      ))}
    </div>
  );
};
