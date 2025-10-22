import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Plus, ExternalLink } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { Badge } from "@/components/ui/badge";
import { Skeleton } from "@/components/ui/skeleton";
import { useRecentProjects } from "@/hooks/useRecentProjects";

export const RecentProjects = () => {
  const navigate = useNavigate();
  const { data: projects, isLoading } = useRecentProjects();
  const projectList = projects ?? [];

  return (
    <Card className="glass">
      <CardHeader className="flex flex-row items-center justify-between">
        <CardTitle>Recent Projects</CardTitle>
        <Button 
          size="sm" 
          onClick={() => navigate("/projects")}
          className="gap-2"
        >
          <Plus className="h-4 w-4" />
          New Project
        </Button>
      </CardHeader>
      <CardContent className="space-y-3">
        {isLoading ? (
          Array.from({ length: 3 }).map((_, index) => (
            <div
              key={`project-skeleton-${index}`}
              className="flex items-center justify-between p-3 rounded-lg bg-card/50"
            >
              <div className="space-y-2">
                <Skeleton className="h-4 w-32" />
                <Skeleton className="h-3 w-24" />
              </div>
              <Skeleton className="h-6 w-20" />
            </div>
          ))
        ) : projectList.length === 0 ? (
          <div className="text-center py-8 text-muted-foreground">
            <p>No projects yet. Create your first project!</p>
          </div>
        ) : (
          projectList.map((project) => (
            <div
              key={project.id}
              className="flex items-center justify-between p-3 rounded-lg bg-card/50 hover:bg-card transition-smooth cursor-pointer"
              onClick={() => navigate(`/projects/${project.id}`)}
            >
              <div className="space-y-1">
                <p className="font-medium">{project.name}</p>
                {project.deadline && (
                  <p className="text-sm text-muted-foreground">
                    Due: {new Date(project.deadline).toLocaleDateString()}
                  </p>
                )}
              </div>
              <div className="flex items-center gap-2">
                <Badge variant={project.status === "active" ? "default" : "secondary"}>
                  {project.status}
                </Badge>
                <ExternalLink className="h-4 w-4 text-muted-foreground" />
              </div>
            </div>
          ))
        )}
      </CardContent>
    </Card>
  );
};
